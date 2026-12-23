//! User-triggered, project-scoped commands. Discovery never evaluates Makefiles.
use super::*;
use gpui_glint::components::{Dialog, Form, FormActions, FormField, IconButton, MenuItem, Tooltip};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Action {
    name: String,
    command: String,
    #[serde(default)]
    target: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionScope {
    Project,
    Global,
}
#[derive(Clone, Debug)]
pub(super) struct ActionEditor {
    root: PathBuf,
    scope: ActionScope,
    original_scope: ActionScope,
    index: Option<usize>,
}
#[derive(Default, Clone, Serialize, Deserialize)]
struct Config {
    #[serde(default)]
    global: Vec<Action>,
    #[serde(default)]
    projects: BTreeMap<PathBuf, Vec<Action>>,
}
struct Run {
    action: Action,
    terminal: Entity<terminal_ui::TerminalView>,
}
pub struct State {
    open: bool,
    pub(super) panel: bool,
    root: Option<PathBuf>,
    discovered: Vec<Action>,
    discovery: Option<Task<()>>,
    error: Option<String>,
    config: Config,
    path: PathBuf,
    before: Option<String>,
    readable: bool,
    runs: HashMap<PathBuf, Run>,
    selected: HashMap<PathBuf, String>,
    confirm_delete: Option<(ActionScope, usize)>,
    pub(super) editor: Option<ActionEditor>,
    name: Entity<TextEntry>,
    command: Entity<TextEntry>,
}
impl State {
    pub fn new(anchor: &Path, cx: &mut Context<AgentWorkspace>) -> Self {
        let path = anchor.with_file_name("project-actions.json");
        let loaded = atomic_file::current(&path).and_then(|text| {
            let config = text
                .as_deref()
                .map(serde_json::from_str::<Config>)
                .transpose()
                .map_err(|e| format!("项目操作配置无效：{e}"))?
                .unwrap_or_default();
            Ok((text, config))
        });
        let (before, config, error, readable) = match loaded {
            Ok((text, config)) => (text, config, None, true),
            Err(error) => (None, Config::default(), Some(error), false),
        };
        Self {
            open: false,
            panel: false,
            root: None,
            discovered: vec![],
            discovery: None,
            error,
            config,
            path,
            before,
            readable,
            runs: HashMap::new(),
            selected: HashMap::new(),
            confirm_delete: None,
            editor: None,
            name: cx.new(|cx| TextEntry::new(cx, "例如：启动开发", "")),
            command: cx.new(|cx| TextEntry::new(cx, "例如：cargo run -p glint-workbench", "")),
        }
    }
    fn save(&mut self, config: Config) -> Result<(), String> {
        if !self.readable {
            return Err("配置读取失败，未覆盖原文件".into());
        }
        let text = serde_json::to_string_pretty(&config).map_err(|e| e.to_string())?;
        let parent = self.path.parent().ok_or("配置目录无效")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let path = parent
            .canonicalize()
            .map_err(|e| e.to_string())?
            .join("project-actions.json");
        atomic_file::replace(&path, self.before.as_deref(), &text)?;
        self.before = Some(text);
        self.config = config;
        Ok(())
    }
}

fn make_actions(source: &str) -> Vec<Action> {
    let mut seen = HashSet::new();
    let mut actions = vec![];
    let mut define_depth = 0usize;
    let mut continuation = false;
    for line in source.lines() {
        let continued = continuation;
        continuation = line.trim_end().ends_with('\\');
        if continued || line.starts_with('\t') {
            continue;
        }
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with("define ") {
            define_depth += 1;
            continue;
        }
        if line == "endef" {
            define_depth = define_depth.saturating_sub(1);
            continue;
        }
        if define_depth > 0 {
            continue;
        }
        let Some((targets, rest)) = line.split_once(':') else {
            continue;
        };
        if targets.contains(['=', '$', '%', '\\']) || rest.starts_with('=') {
            continue;
        }
        for target in targets.split_whitespace() {
            // Deliberately offer only literal, shell-safe targets. Computed and
            // pattern rules cannot be discovered without evaluating make code.
            if target.starts_with(['.', '-'])
                || !target
                    .chars()
                    .all(|c| c.is_alphanumeric() || "_./-".contains(c))
            {
                continue;
            }
            if seen.insert(target.to_string()) {
                actions.push(Action {
                    name: target.into(),
                    command: format!("make {target}"),
                    target: Some(target.into()),
                });
            }
        }
    }
    actions
}

async fn discover(root: PathBuf) -> Result<Vec<Action>, String> {
    const NAMES: [&str; 3] = ["GNUmakefile", "makefile", "Makefile"];
    if ssh_project::is_remote(&root) {
        let remote = ssh_project::Remote::from_path(&root)?;
        // Probe names via read-only file operations; never invoke make, even -n.
        for name in NAMES {
            let first = remote.action("read_file", serde_json::json!({"path":name,"line_numbers":false,"include_metadata":true,"lines":500}), false).await;
            let first = match first {
                Ok(value) => value,
                Err(error) if error.contains("No such file") || error.contains("不存在") => {
                    continue;
                }
                Err(error) => return Err(error),
            };
            let mut text = first["content"].as_str().unwrap_or_default().to_string();
            let mut next = first["next_line"].as_u64();
            while let Some(start) = next {
                if text.len() > 2 * 1024 * 1024 || start > 20000 {
                    return Err("Makefile 过大，未完成识别".into());
                }
                let page = remote.action("read_file", serde_json::json!({"path":name,"line_numbers":false,"include_metadata":true,"lines":500,"start_line":start}), false).await?;
                text.push_str(page["content"].as_str().unwrap_or_default());
                next = page["next_line"].as_u64();
            }
            return Ok(make_actions(&text));
        }
        return Ok(vec![]);
    }
    tokio::task::spawn_blocking(move || {
        for name in NAMES {
            let path = root.join(name);
            match std::fs::metadata(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.to_string()),
                Ok(meta) if meta.len() > 2 * 1024 * 1024 => {
                    return Err("Makefile 超过 2MB，未识别".into());
                }
                Ok(_) => {
                    return std::fs::read_to_string(path)
                        .map(|text| make_actions(&text))
                        .map_err(|e| e.to_string());
                }
            }
        }
        Ok(vec![])
    })
    .await
    .map_err(|e| e.to_string())?
}

fn action_command(action: &Action) -> String {
    action
        .target
        .as_ref()
        .map(|target| format!("make -- {target}"))
        .unwrap_or_else(|| action.command.clone())
}

impl AgentWorkspace {
    pub(super) fn running_project_action_tasks(&self, cx: &App) -> Vec<(PathBuf, String)> {
        let mut tasks: Vec<_> = self
            .project_actions
            .runs
            .iter()
            .filter(|(_, run)| run.terminal.read(cx).busy())
            .map(|(root, run)| (root.clone(), run.action.name.clone()))
            .collect();
        tasks.sort_by(|a, b| a.0.cmp(&b.0));
        tasks
    }
    pub(super) fn project_action_task_outcome(
        &self,
        root: &std::path::Path,
        cx: &App,
    ) -> gpui_glint::components::BackgroundTaskState {
        self.project_actions
            .runs
            .get(root)
            .map(|run| run.terminal.read(cx).background_task_state())
            .unwrap_or(gpui_glint::components::BackgroundTaskState::Finished)
    }
    fn active_project_action_root(&self) -> Option<PathBuf> {
        self.panel_repository_root(crate::panel_repositories::Panel::Terminal)
            .or_else(|| self.history.active().project.clone())
    }

    pub(super) fn sync_project_actions(&mut self, cx: &mut Context<Self>) {
        for run in self.project_actions.runs.values() {
            run.terminal
                .update(cx, |view, cx| view.set_theme(self.theme, cx));
        }
        if self.project_actions.root != self.active_project_action_root() {
            self.refresh_project_actions(cx);
        }
    }
    fn refresh_project_actions(&mut self, cx: &mut Context<Self>) {
        let root = self.active_project_action_root();
        self.project_actions.root = root.clone();
        self.project_actions.confirm_delete = None;
        self.project_actions.discovered.clear();
        self.project_actions.discovery = None;
        if self.project_actions.readable {
            self.project_actions.error = None;
        }
        let Some(root) = root else {
            cx.notify();
            return;
        };
        match provider::Job::start(discover(root.clone())) {
            Err(e) => self.project_actions.error = Some(e),
            Ok(job) => {
                self.project_actions.discovery = Some(cx.spawn(async move |weak, cx| {
                    let result = job.result().await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.project_actions.root.as_ref() != Some(&root) {
                            return;
                        }
                        if let Some(task) = this.project_actions.discovery.take() {
                            task.detach();
                        }
                        match result {
                            Ok(actions) => this.project_actions.discovered = actions,
                            Err(e) => this.project_actions.error = Some(e),
                        }
                        cx.notify();
                    });
                }))
            }
        }
        cx.notify();
    }
    fn run_project_action(
        &mut self,
        root: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .project_actions
            .runs
            .get(&root)
            .is_some_and(|r| r.terminal.read(cx).busy())
        {
            return;
        }
        let command = action_command(&action);
        let owner = cx.entity().downgrade();
        let terminal = cx.new(|cx| {
            let mut view = terminal_ui::TerminalView::new_action(root.clone(), command, self.theme, cx);
            view.set_owner(owner);
            view
        });
        cx.subscribe(&terminal, |_, _, _: &terminal_ui::StatusChanged, cx| {
            cx.notify()
        })
        .detach();
        let project = root.clone();
        cx.subscribe(
            &terminal,
            move |this, _, _: &terminal_ui::WorkspaceActivity, cx| {
                this.workspace_terminal_activity(&project, cx)
            },
        )
        .detach();
        let project = root.clone();
        cx.subscribe(
            &terminal,
            move |this, _, event: &terminal_ui::OpenFile, cx| {
                this.open_terminal_output(&project, event, cx)
            },
        )
        .detach();
        cx.subscribe(
            &terminal,
            |this, _, event: &terminal_ui::SendToChat, cx| {
                this.send_context_to_chat(event.label.clone(), event.content.clone(), cx);
            },
        )
        .detach();
        window.focus(&terminal.read(cx).focus_handle(cx), cx);
        self.select_terminal_tab(root.clone(), terminal.entity_id());
        self.project_actions
            .selected
            .insert(root.clone(), action.name.clone());
        self.project_actions
            .runs
            .insert(root, Run { action, terminal });
        self.project_actions.open = false;
        self.project_actions.panel = false;
        self.background_tasks(cx);
        if self.terminal_ui.bottom {
            self.project_files
                .update(cx, |files, cx| files.close_git_log_bottom(cx));
        }
        self.terminal_ui.open = true;
        cx.notify();
    }
    pub(super) fn quick_commands_for_project(&self, root: &Path) -> Vec<(String, String)> {
        let mut commands = Vec::new();
        let mut seen = HashSet::new();
        if let Some(actions) = self.project_actions.config.projects.get(root) {
            for action in actions {
                let pair = (action.name.clone(), action_command(action));
                if seen.insert(pair.clone()) {
                    commands.push(pair);
                }
            }
        }
        for action in &self.project_actions.config.global {
            let pair = (action.name.clone(), action_command(action));
            if seen.insert(pair.clone()) {
                commands.push(pair);
            }
        }
        commands
    }

    pub(super) fn edit_project_action_with_command(
        &mut self,
        root: PathBuf,
        prefill_command: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let command = prefill_command.trim().to_owned();
        let suggested_name = if command.is_empty() {
            String::new()
        } else {
            command.chars().take(24).collect()
        };
        self.project_actions.name.update(cx, |input, cx| {
            input.set_theme(self.theme, cx);
            input.set_value(&suggested_name, cx);
        });
        self.project_actions.command.update(cx, |input, cx| {
            input.set_theme(self.theme, cx);
            input.set_value(&command, cx);
        });
        self.project_actions.editor = Some(ActionEditor {
            root,
            scope: ActionScope::Project,
            original_scope: ActionScope::Project,
            index: None,
        });
        self.project_actions.confirm_delete = None;
        self.project_actions.open = false;
        window.focus(&self.project_actions.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn edit_project_action(
        &mut self,
        root: PathBuf,
        scope: ActionScope,
        index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = index
            .and_then(|i| match scope {
                ActionScope::Project => self.project_actions.config.projects.get(&root)?.get(i),
                ActionScope::Global => self.project_actions.config.global.get(i),
            })
            .cloned();
        self.project_actions.name.update(cx, |input, cx| {
            input.set_theme(self.theme, cx);
            input.set_value(action.as_ref().map_or("", |a| a.name.as_str()), cx);
        });
        self.project_actions.command.update(cx, |input, cx| {
            input.set_theme(self.theme, cx);
            input.set_value(action.as_ref().map_or("", |a| a.command.as_str()), cx);
        });
        self.project_actions.editor = Some(ActionEditor {
            root,
            scope,
            original_scope: scope,
            index,
        });
        self.project_actions.confirm_delete = None;
        self.project_actions.open = false;
        window.focus(&self.project_actions.name.focus_handle(cx), cx);
        cx.notify();
    }
    fn save_project_action(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.project_actions.editor.clone() else {
            return;
        };
        let name = self
            .project_actions
            .name
            .read(cx)
            .value()
            .trim()
            .to_string();
        let command = self
            .project_actions
            .command
            .read(cx)
            .value()
            .trim()
            .to_string();
        if name.is_empty() || command.is_empty() || command.contains(['\0', '\n', '\r']) {
            self.project_actions.error = Some("请填写名称和单行命令".into());
            cx.notify();
            return;
        }
        let mut config = self.project_actions.config.clone();
        let action = Action {
            name,
            command,
            target: None,
        };
        match (editor.index, editor.scope == editor.original_scope) {
            (Some(index), true) => match editor.scope {
                ActionScope::Project => {
                    let actions = config.projects.entry(editor.root).or_default();
                    if index < actions.len() {
                        actions[index] = action;
                    } else {
                        actions.push(action);
                    }
                }
                ActionScope::Global => {
                    if index < config.global.len() {
                        config.global[index] = action;
                    } else {
                        config.global.push(action);
                    }
                }
            },
            (Some(index), false) => {
                match editor.original_scope {
                    ActionScope::Project => {
                        if let Some(actions) = config.projects.get_mut(&editor.root)
                            && index < actions.len()
                        {
                            actions.remove(index);
                        }
                    }
                    ActionScope::Global => {
                        if index < config.global.len() {
                            config.global.remove(index);
                        }
                    }
                }
                match editor.scope {
                    ActionScope::Project => config.projects.entry(editor.root).or_default().push(action),
                    ActionScope::Global => config.global.push(action),
                }
            }
            (None, _) => match editor.scope {
                ActionScope::Project => config.projects.entry(editor.root).or_default().push(action),
                ActionScope::Global => config.global.push(action),
            },
        }
        match self.project_actions.save(config) {
            Ok(()) => {
                self.project_actions.editor = None;
                self.project_actions.error = None;
            }
            Err(e) => self.project_actions.error = Some(e),
        }
        cx.notify();
    }
    fn actions_for_project(&self, root: &Path) -> (Vec<Action>, usize, usize) {
        let mut actions = self
            .project_actions
            .config
            .projects
            .get(root)
            .cloned()
            .unwrap_or_default();
        let project_count = actions.len();
        actions.extend(self.project_actions.config.global.clone());
        let global_count = self.project_actions.config.global.len();
        if self.project_actions.root.as_deref() == Some(root) {
            actions.extend(self.project_actions.discovered.clone());
        }
        (actions, project_count, global_count)
    }

    fn selected_project_action(&self, root: &Path) -> Option<Action> {
        let (actions, _, _) = self.actions_for_project(root);
        if let Some(selected_name) = self.project_actions.selected.get(root)
            && let Some(found) = actions.iter().find(|action| &action.name == selected_name)
        {
            return Some(found.clone());
        }
        actions.into_iter().next()
    }

    pub(super) fn project_action_trigger(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let root = self.active_project_action_root();
        let busy = root
            .as_ref()
            .and_then(|r| self.project_actions.runs.get(r))
            .is_some_and(|r| r.terminal.read(cx).busy());
        let selected_action = root.as_ref().and_then(|r| self.selected_project_action(r));
        let selector_label = selected_action
            .as_ref()
            .map(|action| action.name.clone())
            .unwrap_or_else(|| "运行配置".into());
        let trigger = div()
            .id("agent-topbar-actions")
            .debug_selector(|| "agent-topbar-actions".into())
            .h(px(26.))
            .max_w(px(150.))
            .px(px(8.))
            .hover(move |style| style.bg(rgb(p.accent_tint)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_1()
            .text_size(px(12.))
            .text_color(rgb(p.text))
            .child(div().min_w_0().truncate().child(selector_label))
            .child(
                Icon::ChevronDown
                    .render(12.)
                    .flex_shrink_0()
                    .text_color(rgb(p.text_muted)),
            );
        let mut content = div().flex().flex_col().min_w_0();
        if let Some(root) = root.clone() {
            content = content.child(
                Tooltip::new(
                    div()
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
                                .child(ssh_project::label(&root)),
                        )
                        .when(busy, |header| {
                            header.child(
                                div()
                                    .px_1()
                                    .rounded(px(4.))
                                    .text_size(px(10.))
                                    .text_color(rgb(p.accent))
                                    .bg(rgb(p.accent_tint))
                                    .child("运行中"),
                            )
                        }),
                    root.to_string_lossy().into_owned(),
                )
                .theme(self.theme)
                .render(cx),
            );
            let (actions, project_count, global_count) = self.actions_for_project(&root);
            let custom_count = project_count + global_count;
            let mut list = div()
                .id("project-actions-list")
                .max_h(px(320.))
                .overflow_y_scroll()
                .flex()
                .flex_col();
            for (index, action) in actions.into_iter().enumerate() {
                if index == 0 && project_count > 0 {
                    list = list.child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("当前项目 · {project_count}")),
                    );
                }
                if index == project_count && global_count > 0 {
                    list = list.child(
                        div()
                            .px_2()
                            .pt_2()
                            .pb_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("全局（跨项目） · {global_count}")),
                    );
                }
                if index == custom_count {
                    list = list.child(
                        Tooltip::new(
                            div()
                                .px_2()
                                .pt_2()
                                .pb_1()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(format!(
                                    "Makefile · {}",
                                    self.project_actions.discovered.len()
                                )),
                            "识别根目录 Makefile 中的静态目标；不展开 include、变量和模式规则",
                        )
                        .theme(self.theme)
                        .render(cx),
                    );
                }
                let project = root.clone();
                let edit_root = root.clone();
                let delete_root = root.clone();
                let item_scope = if index < project_count {
                    Some((ActionScope::Project, index))
                } else if index < custom_count {
                    Some((ActionScope::Global, index - project_count))
                } else {
                    None
                };
                let is_selected = selected_action
                    .as_ref()
                    .is_some_and(|sel| sel.name == action.name);
                let is_confirming_delete = item_scope
                    .is_some_and(|key| self.project_actions.confirm_delete == Some(key));
                let row_group = SharedString::from(format!("project-action-row-{index}"));
                let row_hover_bg = rgb(p.surface_subtle);
                let icon_hover_bg = if self.theme.is_dark() {
                    gpui::rgba(0xffffff18)
                } else {
                    gpui::rgba(0x00000010)
                };
                let danger = self.theme.tokens().danger;
                let row = div()
                    .group(row_group.clone())
                    .flex()
                    .flex_shrink_0()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .pr_1()
                    .rounded(px(6.))
                    .when(is_confirming_delete, |s| s.bg(row_hover_bg))
                    .hover(move |s| s.bg(row_hover_bg))
                    .child(
                        div()
                            .id(SharedString::from(format!("project-action-{index}")))
                            .debug_selector(move || format!("project-action-{index}"))
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .cursor_pointer()
                            .child(
                                div()
                                    .w(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.text))
                                    .when(is_selected, |check| {
                                        check.child(Icon::Check.render(13.))
                                    }),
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
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(action.name.clone()),
                                    )
                                    .child(
                                        Tooltip::new(
                                            div()
                                                .w_full()
                                                .truncate()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(action.command.clone()),
                                            action.command.clone(),
                                        )
                                        .theme(self.theme)
                                        .render(cx)
                                        .min_w_0()
                                        .w_full(),
                                    ),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.project_actions
                                    .selected
                                    .insert(project.clone(), action.name.clone());
                                this.project_actions.confirm_delete = None;
                                this.project_actions.open = false;
                                cx.notify();
                            })),
                    )
                    .when_some(item_scope, |row, (scope, scoped_index)| {
                        if is_confirming_delete {
                            row.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id(("project-action-confirm-delete", index))
                                            .debug_selector(move || {
                                                format!("project-action-confirm-delete-{index}")
                                            })
                                            .h(px(22.))
                                            .px(px(7.))
                                            .rounded(px(5.))
                                            .bg(rgb(danger))
                                            .text_color(rgb(0xffffff))
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.9))
                                            .child("确认删除")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let mut config =
                                                    this.project_actions.config.clone();
                                                match scope {
                                                    ActionScope::Project => {
                                                        if let Some(actions) =
                                                            config.projects.get_mut(&delete_root)
                                                            && scoped_index < actions.len()
                                                        {
                                                            actions.remove(scoped_index);
                                                        }
                                                    }
                                                    ActionScope::Global => {
                                                        if scoped_index < config.global.len() {
                                                            config.global.remove(scoped_index);
                                                        }
                                                    }
                                                }
                                                this.project_actions.confirm_delete = None;
                                                if let Err(e) = this.project_actions.save(config) {
                                                    this.project_actions.error = Some(e);
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("project-action-cancel-delete", index))
                                            .h(px(22.))
                                            .px(px(6.))
                                            .rounded(px(5.))
                                            .text_color(rgb(p.text_muted))
                                            .text_size(px(11.))
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(icon_hover_bg).text_color(rgb(p.text))
                                            })
                                            .child("取消")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.project_actions.confirm_delete = None;
                                                cx.notify();
                                            })),
                                    ),
                            )
                        } else {
                            row.child(
                                div()
                                    .flex()
                                    .flex_shrink_0()
                                    .items_center()
                                    .gap(px(2.))
                                    .opacity(0.)
                                    .group_hover(row_group.clone(), |s| s.opacity(1.))
                                    .child(
                                        div()
                                            .id(("project-action-edit", index))
                                            .debug_selector(move || {
                                                format!("project-action-edit-{index}")
                                            })
                                            .size(px(24.))
                                            .rounded(px(6.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(icon_hover_bg).text_color(rgb(p.text))
                                            })
                                            .child(Icon::Pencil.render(14.))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.edit_project_action(
                                                    edit_root.clone(),
                                                    scope,
                                                    Some(scoped_index),
                                                    window,
                                                    cx,
                                                )
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("project-action-delete", index))
                                            .debug_selector(move || {
                                                format!("project-action-delete-{index}")
                                            })
                                            .size(px(24.))
                                            .rounded(px(6.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .cursor_pointer()
                                            .hover(move |s| {
                                                s.bg(icon_hover_bg).text_color(rgb(danger))
                                            })
                                            .child(Icon::Trash.render(14.))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.project_actions.confirm_delete =
                                                    Some((scope, scoped_index));
                                                cx.notify();
                                            })),
                                    ),
                            )
                        }
                    });
                list = list.child(row);
            }
            content = content.child(list);
            if self.project_actions.discovery.is_some() {
                content = content.child(
                    div()
                        .px_2()
                        .py_3()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child("正在识别 Makefile…"),
                );
            } else if custom_count == 0 && self.project_actions.discovered.is_empty() {
                content = content.child(
                    div()
                        .px_2()
                        .py_4()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("暂无操作，添加命令或在项目根目录创建 Makefile"),
                );
            }
            let add_root = root.clone();
            content = content.child(
                div()
                    .mt_2()
                    .pt_1()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div().flex_1().min_w_0().child(
                            MenuItem::new("add-project-action", "添加操作…")
                                .icon(Icon::Plus)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "add-project-action".into())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.edit_project_action(
                                        add_root.clone(),
                                        ActionScope::Project,
                                        None,
                                        window,
                                        cx,
                                    )
                                })),
                        ),
                    )
                    .child(
                        Tooltip::new(
                            IconButton::new(Icon::Refresh, "刷新 Makefile")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "refresh-project-actions".into())
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.refresh_project_actions(cx)),
                                ),
                            "刷新 Makefile 操作",
                        )
                        .theme(self.theme)
                        .render(cx),
                    ),
            );
            if self.project_actions.runs.contains_key(&root) {
                content = content.child(
                    MenuItem::new("show-project-action-output", "显示运行输出")
                        .icon(Icon::Shell)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(root) = this.active_project_action_root() {
                                if let Some((_, terminal)) = this.project_action_terminal(&root) {
                                    this.select_terminal_tab(root, terminal.entity_id());
                                }
                            }
                            this.project_actions.panel = false;
                            if this.terminal_ui.bottom {
                                this.project_files
                                    .update(cx, |files, cx| files.close_git_log_bottom(cx));
                            }
                            this.terminal_ui.open = true;
                            this.project_actions.open = false;
                            cx.notify();
                        })),
                );
            }
        } else {
            content = content.child(div().p_2().child("请先打开项目"));
        }
        content = content.when_some(self.project_actions.error.clone(), |body, e| {
            body.child(div().p_2().text_color(rgb(0xd9342b)).child(e))
        });
        let weak = cx.entity().downgrade();
        let selector = Popover::new("project-actions", trigger, content)
            .open(self.project_actions.open)
            .width(320.)
            .padding(6.)
            .theme(self.theme)
            .on_open_change(move |open, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.project_actions.open = open;
                    if open {
                        this.refresh_project_actions(cx);
                    } else {
                        this.project_actions.confirm_delete = None;
                    }
                    cx.notify();
                });
            });
        let run_root = root.clone();
        let run_action = selected_action.clone();
        let play_color = self.theme.color(0x16833a);
        let run_button = IconButton::new(
            if busy { Icon::Pulse } else { Icon::Play },
            if busy {
                "正在运行项目操作"
            } else {
                "运行当前项目操作"
            },
        )
        .plain()
        .theme(self.theme)
        .render()
        .size(px(26.))
        .rounded(px(0.))
        .debug_selector(|| "project-action-run".into())
        .text_color(rgb(play_color))
        .on_click(cx.listener(move |this, _, window, cx| {
            if let (Some(root), Some(action)) = (run_root.clone(), run_action.clone()) {
                this.run_project_action(root, action, window, cx);
            } else {
                this.project_actions.open = !this.project_actions.open;
                if this.project_actions.open {
                    this.refresh_project_actions(cx);
                }
                cx.notify();
            }
        }));
        div()
            .flex()
            .items_center()
            .rounded(px(6.))
            .bg(rgb(p.surface_subtle))
            .overflow_hidden()
            .child(selector)
            .child(div().w(px(1.)).h(px(14.)).bg(rgb(p.border)))
            .child(run_button)
    }
    pub(super) fn project_action_editor(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let p = self.theme.palette();
        let editor = self.project_actions.editor.as_ref();
        let root = editor
            .map(|e| ssh_project::label(&e.root))
            .unwrap_or_default();
        let scope = editor.map(|e| e.scope).unwrap_or(ActionScope::Project);
        let name_focus = self.project_actions.name.focus_handle(cx);
        let command_focus = self.project_actions.command.focus_handle(cx);
        let weak_submit = cx.entity().downgrade();
        let weak_cancel = cx.entity().downgrade();
        let scope_button = |target: ActionScope, label: &'static str| {
            let active = scope == target;
            Button::new(label)
                .size(ButtonSize::Small)
                .kind(if active {
                    ButtonKind::Tinted
                } else {
                    ButtonKind::Glass
                })
                .theme(self.theme)
                .render()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(editor) = this.project_actions.editor.as_mut() {
                        editor.scope = target;
                        cx.notify();
                    }
                }))
        };
        let scope_row = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.text))
                    .child("作用范围"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(scope_button(ActionScope::Project, "当前项目"))
                    .child(scope_button(ActionScope::Global, "全局（跨项目）")),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if scope == ActionScope::Global {
                        "在所有项目的顶部运行配置与终端右键快捷指令中均可见"
                    } else {
                        "仅在当前项目中可见"
                    }),
            );
        let cancel = div()
            .id("project-action-cancel")
            .h(px(32.))
            .px_3()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(12.5))
            .text_color(rgb(p.text_muted))
            .cursor_pointer()
            .hover(move |s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
            .on_click(move |_, _, cx| {
                let _ = weak_cancel.update(cx, |this, cx| {
                    this.project_actions.editor = None;
                    cx.notify();
                });
            })
            .child("取消");
        let mut form = Form::new()
            .id("project-action-form")
            .theme(self.theme)
            .submit_on_enter(true)
            .child(scope_row)
            .child(
                FormField::new(
                    "project-action-name",
                    "操作名称",
                    self.project_actions.name.clone(),
                )
                .focused(name_focus.is_focused(window))
                .required(true)
                .theme(self.theme)
                .render(),
            )
            .child(
                FormField::new(
                    "project-action-command",
                    "命令",
                    self.project_actions.command.clone(),
                )
                .focused(command_focus.is_focused(window))
                .required(true)
                .description("单行 shell 命令，在当前项目根目录执行")
                .theme(self.theme)
                .render(),
            )
            .actions(
                FormActions::new("保存")
                    .id("project-action-save")
                    .theme(self.theme)
                    .full_width(false)
                    .secondary(cancel),
            )
            .on_submit(move |_, _, cx| {
                let _ = weak_submit.update(cx, |this, cx| this.save_project_action(cx));
            });
        if let Some(error) = &self.project_actions.error {
            form = form.error(error.clone());
        }
        let subtitle = if scope == ActionScope::Global {
            "所有项目通用 · 项目终端默认 shell".to_owned()
        } else {
            format!("{root} · 项目终端默认 shell")
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(p.text))
                            .child("自定义快捷指令"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .child(subtitle),
                    ),
            )
            .child(form.render());
        let weak = cx.entity().downgrade();
        Dialog::new("project-action-editor", body)
            .width(480.)
            .theme(self.theme)
            .focus_handles([name_focus, command_focus])
            .on_close(move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.project_actions.editor = None;
                    cx.notify();
                });
            })
            .render()
    }
    pub(super) fn project_action_terminal(
        &self,
        root: &Path,
    ) -> Option<(String, Entity<terminal_ui::TerminalView>)> {
        self.project_actions
            .runs
            .get(root)
            .map(|run| (run.action.name.clone(), run.terminal.clone()))
    }
    pub(super) fn close_project_action_terminal(&mut self, root: &Path) {
        self.project_actions.runs.remove(root);
    }
    pub(super) fn project_action_panel(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.tabbed_terminal_panel(self.history.active().project.clone(), true, cx)
            .debug_selector(|| "project-action-output".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn terminal_tabs_share_action_output_and_interactive_shells(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) = cx.add_window_view(|_, cx| {
            AgentWorkspace::with_path(dir.path().join("sessions.json"), cx)
        });
        window.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.history.active_mut().project = Some(root.clone());
                host.run_project_action(
                    root.clone(),
                    Action {
                        name: "test action".into(),
                        command: "exit 0".into(),
                        target: None,
                    },
                    window,
                    cx,
                );
                let action = host.project_actions.runs[&root].terminal.clone();
                host.new_terminal_tab(root.clone(), window, cx);
                assert_eq!(host.project_actions.runs[&root].terminal, action);
                assert!(action.read(cx).busy());
            })
        });
        window.run_until_parked();
        host.read_with(window, |host, _| {
            assert!(host.terminal_ui.open);
            assert!(!host.project_actions.panel);
        });
        assert!(window.debug_bounds("project-terminal-dock").is_some());
        host.update(window, |host, cx| {
            let terminal = host.project_actions.runs[&root].terminal.clone();
            terminal.update(cx, |view, cx| view.stop(cx));
        });
    }
    #[test]
    fn discovers_literal_rules_without_recipes_assignments_or_patterns() {
        let source = "VAR := value\n.PHONY: test clean\nall test: dep\n\techo bad: fake\nclean::\n%.o: %.c\n$(DYNAMIC):\n$(shell echo injected):\nfoo bar &: dep\ndefine SCRIPT\nnot-a-target: text\nendef\nnext:; echo okay\n构建:\n";
        let targets: Vec<_> = make_actions(source).into_iter().map(|a| a.name).collect();
        assert_eq!(
            targets,
            ["all", "test", "clean", "foo", "bar", "next", "构建"]
        );
    }
    #[tokio::test]
    async fn discovery_obeys_make_filename_precedence_and_never_executes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Makefile"), "lower:\n").unwrap();
        std::fs::write(
            dir.path().join("GNUmakefile"),
            "$(shell touch SHOULD_NOT_EXIST)\nhigher:\n",
        )
        .unwrap();
        let actions = discover(dir.path().into()).await.unwrap();
        assert_eq!(actions[0].name, "higher");
        assert_eq!(actions.len(), 1);
        assert!(!dir.path().join("SHOULD_NOT_EXIST").exists());
    }

    #[gpui::test]
    fn topbar_opens_actions_and_custom_commands_persist_per_project(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        cx.update(crate::initialize);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sessions.json");
        std::fs::write(
            dir.path().join("providers.json"),
            r#"{"providers":[],"active":null,"active_model":""}"#,
        )
        .unwrap();
        let (host, window) =
            cx.add_window_view(|_, cx| AgentWorkspace::with_path(path.clone(), cx));
        window.simulate_resize(size(px(1440.), px(900.)));
        host.update(window, |host, cx| {
            host.history.active_mut().project = Some(dir.path().into());
            host.terminal_ui.open = true;
            cx.notify();
        });
        window.run_until_parked();
        let trigger = window.debug_bounds("agent-topbar-actions").unwrap();
        window.simulate_click(trigger.center(), Default::default());
        window.run_until_parked();
        host.read_with(window, |host, _| assert!(host.project_actions.open));
        let add = window.debug_bounds("add-project-action").unwrap();
        window.simulate_click(add.center(), Default::default());
        window.run_until_parked();
        host.update(window, |host, cx| {
            host.project_actions
                .name
                .update(cx, |input, cx| input.set_value("检查", cx));
            host.project_actions
                .command
                .update(cx, |input, cx| input.set_value("cargo check", cx));
            host.save_project_action(cx);
            assert!(
                host.project_actions.editor.is_none(),
                "{:?}",
                host.project_actions.error
            );
            assert_eq!(
                host.project_actions.config.projects[dir.path()][0].command,
                "cargo check"
            );
            assert!(
                !host
                    .project_actions
                    .config
                    .projects
                    .contains_key(&dir.path().join("other"))
            );
        });
        let loaded: Config = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join("project-actions.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(loaded.projects[dir.path()][0].name, "检查");
        // External changes must not be overwritten by a stale editor.
        std::fs::write(dir.path().join("project-actions.json"), "external change").unwrap();
        host.update(window, |host, _| {
            assert!(host.project_actions.save(Config::default()).is_err());
            assert_eq!(host.project_actions.config.projects[dir.path()].len(), 1);
        });
    }
}
