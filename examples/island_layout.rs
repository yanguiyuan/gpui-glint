//! Interactive IslandLayout demo: cargo run --example island_layout
//!
//! Demonstrates:
//! - `IslandLayout` with TopBar, leftmost IconSidebar, StatusBar, and four resizable panels
//!   (`MainLeftPanel`, `MainCenterPanel`, `MainBottomPanel`, `MainRightPanel`).
//! - Independent views implementing `IslandViewContributor` and consuming `DatabaseService`
//!   and `NetworkService` trait objects from `ServiceRegistry`.
//! - Cross-panel communication strictly through GPUI `Action`s via `ActionDispatcher`.

use gpui::{
    App, AppContext, Bounds, Context, Entity, Focusable, Render, SharedString, Window,
    WindowBounds, div, prelude::*, px, rgb, size,
};
use gpui_glint::{
    components::{
        ActionDispatcher, Button, ButtonKind, ButtonSize, CloseOverlay, CommitDetailPanel,
        CommitDetailPanelConfig, ConflictKind, ConflictMergePanel, ConflictMergePanelConfig,
        DatabaseService, DbQueryResult, DbRow, DbValue, DiffLine, DiffLineKind, DiffStyle,
        DiffViewPanel, DiffViewPanelConfig, FileTreePanel, FileTreePanelConfig,
        FileTreePanelEvent, GitChangesPanel, GitChangesPanelConfig, GitChangesPanelEvent,
        GitHistoryPanel, GitHistoryPanelConfig, GitHistoryPanelEvent, GlintAssets, Icon,
        IconSidebarGroup, IconSidebarItem, IslandLayout, IslandLayoutConfig, IslandRegistrar,
        IslandViewContext, IslandViewContributor, LayoutCommand, MainBottomPanel, MainCenterPanel,
        MainLeftPanel, MainRightPanel, NetworkFetch, NetworkResponse, NetworkService,
        NotificationActionItem, NotificationLevel, NotificationPanel, NotificationPanelConfig,
        NotificationPanelEvent, OverlayPanel, OverlayPlacement, PanelSlot, ServiceError,
        ServiceFuture, ServiceRegistry, SetAnimationsEnabled, SetPanelSlotVisible, Shortcut,
        StatusBarAlign, StatusBarItem, TerminalPanel, TerminalPanelEvent, TerminalToolbarItem,
        ToggleCommandPalette, ToggleOverlay, TogglePanelSlot, TopBarAlign, TopBarItem,
        bind_prompt_editor_keys, bind_terminal_keys, bind_text_entry_keys,
    },
    theme::ThemePreset,
};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Cross-panel GPUI Actions
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_demo, no_json)]
struct SelectNoteAction {
    id: i64,
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_demo, no_json)]
struct NoteLoadedAction {
    id: i64,
    title: SharedString,
    remote_status: SharedString,
}

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_demo, no_json)]
struct AppendLogAction {
    line: SharedString,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_demo, no_json)]
struct ToggleThemeAction;

// ---------------------------------------------------------------------------
// Mock L3 Services implementing L4 traits
// ---------------------------------------------------------------------------

struct InMemoryDatabaseService {
    rows: Vec<(i64, String, String)>,
}

impl InMemoryDatabaseService {
    fn seeded() -> Self {
        Self {
            rows: vec![
                (
                    1,
                    "Architecture Overview".into(),
                    "IslandLayout decouples shell geometry from feature views.".into(),
                ),
                (
                    2,
                    "Action Bus".into(),
                    "Panels communicate via typed GPUI actions instead of tight coupling.".into(),
                ),
                (
                    3,
                    "Service Traits".into(),
                    "Views depend on DatabaseService and NetworkService traits.".into(),
                ),
            ],
        }
    }
}

impl DatabaseService for InMemoryDatabaseService {
    fn query(&self, _sql: String, params: Vec<DbValue>) -> ServiceFuture<DbQueryResult> {
        let filter = params.first().and_then(|v| match v {
            DbValue::Integer(id) => Some(*id),
            _ => None,
        });
        let rows = self
            .rows
            .iter()
            .filter(|(id, _, _)| filter.is_none_or(|target| *id == target))
            .map(|(id, title, body)| {
                DbRow::new(
                    vec!["id".into(), "title".into(), "body".into()],
                    vec![
                        DbValue::Integer(*id),
                        DbValue::Text(title.clone()),
                        DbValue::Text(body.clone()),
                    ],
                )
            })
            .collect();
        let result = DbQueryResult {
            columns: vec!["id".into(), "title".into(), "body".into()],
            rows,
            affected_rows: 0,
        };
        Box::pin(async move { Ok(result) })
    }

    fn execute(&self, _sql: String, _params: Vec<DbValue>) -> ServiceFuture<u64> {
        Box::pin(async { Ok(0) })
    }
}

struct MockNetworkService;

impl NetworkService for MockNetworkService {
    fn fetch(&self, call: NetworkFetch) -> ServiceFuture<NetworkResponse> {
        let body = format!(
            r#"{{"url":"{}","status":"synced","latency_ms":18}}"#,
            call.url
        );
        Box::pin(async move {
            if call.url.starts_with("https://") {
                Ok(NetworkResponse {
                    status: 200,
                    headers: vec![("content-type".into(), "application/json".into())],
                    body: body.into_bytes(),
                })
            } else {
                Err(ServiceError::Network(format!("unsupported url: {}", call.url)))
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Feature 1: Explorer (MainLeftPanel)
// ---------------------------------------------------------------------------

struct ExplorerView {
    items: Vec<(i64, String)>,
    selected: Option<i64>,
    actions: ActionDispatcher,
}

impl Render for ExplorerView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        div()
            .size_full()
            .p_2()
            .flex()
            .flex_col()
            .gap_1()
            .children(self.items.iter().map(|(id, title)| {
                let id = *id;
                let selected = self.selected == Some(id);
                let title = title.clone();
                div()
                    .id(("note-item", id as usize))
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .when(selected, |el| {
                        el.bg(rgb(p.accent_tint))
                            .text_color(rgb(p.accent))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!selected, |el| {
                        el.text_color(rgb(p.text))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.selected = Some(id);
                        this.actions.dispatch(SelectNoteAction { id }, window, cx);
                        cx.notify();
                    }))
                    .child(title)
            }))
    }
}

struct ExplorerContributor {
    window_handle: gpui::AnyWindowHandle,
}

impl IslandViewContributor for ExplorerContributor {
    fn contributor_id(&self) -> &'static str {
        "explorer"
    }

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        ctx: &IslandViewContext,
        cx: &mut App,
    ) {
        let items = ctx
            .services
            .database()
            .and_then(|db| {
                futures::executor::block_on(db.query("SELECT id, title FROM notes".into(), vec![]))
                    .ok()
            })
            .map(|res| {
                res.rows
                    .into_iter()
                    .filter_map(|row| {
                        Some((row.get_i64("id")?, row.get_str("title")?.to_owned()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let view = cx.new(|_| ExplorerView {
            items,
            selected: Some(1),
            actions: ctx.actions.clone(),
        });
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let actions_for_file = ctx.actions.clone();
        let tree_cwd = cwd.clone();
        let file_tree = cx.new(|cx| {
            FileTreePanel::with_config(
                FileTreePanelConfig {
                    root: Some(tree_cwd),
                    show_header: true,
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            )
        });
        let tree_handle = self.window_handle;
        cx.subscribe(&file_tree, move |_, event: &FileTreePanelEvent, cx| {
            if let FileTreePanelEvent::OpenFile(path) = event {
                let actions = actions_for_file.clone();
                let line_text: SharedString =
                    format!("OpenTreeFile: {}", gpui_glint::paths::display_path(path)).into();
                let _ = cx.update_window(tree_handle, |_, window, cx| {
                    actions.dispatch(AppendLogAction { line: line_text }, window, cx);
                });
            }
        })
        .detach();
        let changes_cwd = cwd.clone();
        let actions_for_changes = ctx.actions.clone();
        let git_changes = cx.new(|cx| {
            GitChangesPanel::with_config(
                GitChangesPanelConfig {
                    root: Some(changes_cwd),
                    show_header: true,
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            )
        });
        let changes_handle = self.window_handle;
        cx.subscribe(&git_changes, move |_, event: &GitChangesPanelEvent, cx| {
            let line_text: Option<SharedString> = match event {
                GitChangesPanelEvent::SelectFile { path, staged } => {
                    Some(format!("SelectChange: {path} (staged={staged})").into())
                }
                GitChangesPanelEvent::OpenFile { path } => {
                    Some(format!("OpenChange: {path}").into())
                }
                GitChangesPanelEvent::OpenStashFile {
                    reference, path, ..
                } => Some(format!("OpenStashFile: {reference} {path}").into()),
                GitChangesPanelEvent::OpenCommit(id) => {
                    Some(format!("OpenCommit: {id}").into())
                }
                _ => None,
            };
            if let Some(line) = line_text {
                let actions = actions_for_changes.clone();
                let _ = cx.update_window(changes_handle, |_, window, cx| {
                    actions.dispatch(AppendLogAction { line }, window, cx);
                });
            }
        })
        .detach();
        registrar.register_main_left(
            MainLeftPanel::new("files", "Files", file_tree)
                .icon(Icon::Folder)
                .order(-1),
        );
        registrar.register_main_left(
            MainLeftPanel::new("explorer", "Notes", view)
                .icon(Icon::Folders)
                .order(0),
        );
        registrar.register_main_left(
            MainLeftPanel::new("changes", "Changes", git_changes)
                .icon(Icon::GitBranch)
                .order(1),
        );
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-explorer", "Toggle Notes", Icon::Folders)
                .group(IconSidebarGroup::primary())
                .order(0)
                .toggle_slot(PanelSlot::MainLeft),
        );
        registrar.register_command(
            LayoutCommand::new("view.toggle-left", "Toggle Notes Sidebar")
                .group("View")
                .category("Layout")
                .keywords("notes explorer sidebar left 侧栏 笔记")
                .icon(Icon::Folders)
                .shortcut(Shortcut::primary("b"))
                .action(TogglePanelSlot {
                    slot: PanelSlot::MainLeft,
                }),
        );
        for (id, key, title) in [(1, "1", "Open Note 1"), (2, "2", "Open Note 2"), (3, "3", "Open Note 3")] {
            registrar.register_command(
                LayoutCommand::new(format!("note.select-{id}"), title)
                    .group("Notes")
                    .category("Navigate")
                    .keywords("note select open 笔记 打开")
                    .icon(Icon::Code)
                    .shortcut(Shortcut::primary(key))
                    .action(SelectNoteAction { id }),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Feature 2: Detail Workspace (MainCenterPanel + TopBar)
// ---------------------------------------------------------------------------

struct DetailView {
    db: Arc<dyn DatabaseService>,
    net: Arc<dyn NetworkService>,
    actions: ActionDispatcher,
    title: SharedString,
    body: SharedString,
    remote_status: SharedString,
}

impl Render for DetailView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(p.text_muted))
                    .child(self.body.clone()),
            )
            .child(
                div()
                    .mt_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .bg(rgb(p.surface_subtle))
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child(format!("Network status: {}", self.remote_status)),
            )
    }
}

struct OverviewView;

impl Render for OverviewView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        div()
            .size_full()
            .p_6()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("Panel Animations Overview"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child("Toggle the Left, Bottom, or Right panels from the icon sidebar or TopBar to see slide + fade show/hide transitions (including seamless mid-flight reversal on rapid toggles)."),
            )
    }
}

struct DetailWorkspaceContributor;

impl IslandViewContributor for DetailWorkspaceContributor {
    fn contributor_id(&self) -> &'static str {
        "detail"
    }

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        ctx: &IslandViewContext,
        cx: &mut App,
    ) {
        let db = ctx.services.require_database().expect("DatabaseService required");
        let net = ctx.services.require_network().expect("NetworkService required");
        let view = cx.new(|_| DetailView {
            db,
            net,
            actions: ctx.actions.clone(),
            title: "Select a note".into(),
            body: "Click any item in the left panel to load via DatabaseService + NetworkService."
                .into(),
            remote_status: "idle".into(),
        });

        registrar.on_entity_action(&view, |this, action: &SelectNoteAction, window, cx| {
            let id = action.id;
            let row = futures::executor::block_on(
                this.db
                    .query("SELECT * FROM notes WHERE id = ?".into(), vec![DbValue::Integer(id)]),
            );
            let net_resp = futures::executor::block_on(
                this.net
                    .fetch(NetworkFetch::get(format!("https://api.example.test/notes/{id}"))),
            );
            if let Ok(result) = row
                && let Some(first) = result.rows.first()
            {
                this.title = first.get_str("title").unwrap_or("Untitled").to_owned().into();
                this.body = first.get_str("body").unwrap_or("").to_owned().into();
            }
            this.remote_status = match net_resp {
                Ok(resp) => format!("HTTP {} · {}", resp.status, resp.text()).into(),
                Err(err) => err.to_string().into(),
            };
            this.actions.dispatch(
                NoteLoadedAction {
                    id,
                    title: this.title.clone(),
                    remote_status: this.remote_status.clone(),
                },
                window,
                cx,
            );
            this.actions.dispatch(
                AppendLogAction {
                    line: format!("Loaded note #{id}: {}", this.title).into(),
                },
                window,
                cx,
            );
            cx.notify();
        });

        registrar.register_main_center(MainCenterPanel::new("detail", "Detail", view));
        let overview = cx.new(|_| OverviewView);
        registrar.register_main_center(
            MainCenterPanel::new("overview", "Overview", overview).order(10),
        );
        let sample_diff = vec![
            DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(1),
                new_number: Some(1),
                text: "pub fn greet(name: &str) -> String {".into(),
            },
            DiffLine {
                kind: DiffLineKind::Deleted,
                old_number: Some(2),
                new_number: None,
                text: "    format!(\"Hello, {name}\")".into(),
            },
            DiffLine {
                kind: DiffLineKind::Added,
                old_number: None,
                new_number: Some(2),
                text: "    format!(\"Hello, {name}! Welcome to gpui-glint.\")".into(),
            },
            DiffLine {
                kind: DiffLineKind::Context,
                old_number: Some(3),
                new_number: Some(3),
                text: "}".into(),
            },
        ];
        let diff_view = cx.new(|cx| {
            DiffViewPanel::from_lines(
                "rust",
                sample_diff,
                DiffViewPanelConfig {
                    badge: "HEAD → 已暂存".into(),
                    path: "src/components/diff_view/panel.rs".into(),
                    diff_style: DiffStyle::Bridge,
                    show_edit_source_button: true,
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            )
        });
        registrar.register_main_center(
            MainCenterPanel::new("diff", "Diff", diff_view).order(20),
        );
        let commit_cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let commit_view = cx.new(|cx| {
            CommitDetailPanel::with_config(
                CommitDetailPanelConfig {
                    root: Some(commit_cwd),
                    commit: "HEAD".into(),
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            )
        });
        registrar.register_main_center(
            MainCenterPanel::new("commit", "Commit", commit_view).order(30),
        );
        let conflict_source = "\
fn render_title() -> &'static str {
<<<<<<< HEAD
    \"Island Layout\"
=======
    \"Floating Islands\"
>>>>>>> feature/islands
}

fn max_width() -> f32 {
<<<<<<< HEAD
    1200.0
=======
    1440.0
>>>>>>> feature/islands
}
";
        let conflict_view = cx.new(|cx| {
            ConflictMergePanel::with_config(
                ConflictMergePanelConfig {
                    label: "src/components/island_layout.rs".into(),
                    language: "rust".into(),
                    kind: ConflictKind::BothModified,
                    original: conflict_source.into(),
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            )
        });
        registrar.register_main_center(
            MainCenterPanel::new("conflict", "Conflict", conflict_view).order(40),
        );
        registrar.register_topbar(
            TopBarItem::custom("brand", TopBarAlign::Left, |theme, _, _| {
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_size(px(12.5))
                    .text_color(rgb(theme.palette().text))
                    .child("IslandLayout Demo")
                    .into_any_element()
            })
            .order(0),
        );
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-detail", "Detail", Icon::Code)
                .group(IconSidebarGroup::primary())
                .order(1)
                .target_panel("detail"),
        );
    }
}

// ---------------------------------------------------------------------------
// Feature 3: Activity Console (MainBottomPanel)
// ---------------------------------------------------------------------------

struct ConsoleView {
    lines: Vec<SharedString>,
}

impl Render for ConsoleView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        div()
            .size_full()
            .p_2p5()
            .flex()
            .flex_col()
            .gap_1()
            .overflow_hidden()
            .text_size(px(11.5))
            .text_color(rgb(p.text_muted))
            .children(self.lines.iter().rev().take(8).cloned().map(|line| div().child(line)))
    }
}

struct ActivityConsoleContributor {
    window_handle: gpui::AnyWindowHandle,
}

impl IslandViewContributor for ActivityConsoleContributor {
    fn contributor_id(&self) -> &'static str {
        "console"
    }

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        ctx: &IslandViewContext,
        cx: &mut App,
    ) {
        let view = cx.new(|_| ConsoleView {
            lines: vec!["Console ready.".into()],
        });
        registrar.on_entity_action(&view, |this, action: &AppendLogAction, _, cx| {
            this.lines.push(action.line.clone());
            cx.notify();
        });
        registrar.register_main_bottom(
            MainBottomPanel::new("console", "Activity", view).icon(Icon::Shell),
        );
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let cwd_label = cwd
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| cwd.to_string_lossy().into_owned());
        let actions_for_hide = ctx.actions.clone();
        let actions_for_all_closed = ctx.actions.clone();
        let actions_for_open_file = ctx.actions.clone();
        let git_cwd = cwd.clone();
        let actions_for_git_close = ctx.actions.clone();
        let actions_for_git_log = ctx.actions.clone();
        let git_history = cx.new(|cx| {
            GitHistoryPanel::with_config(
                GitHistoryPanelConfig {
                    root: Some(git_cwd),
                    compare_branch: "main".into(),
                    horizontal: true,
                    show_header: true,
                    background_visible: true,
                    ..Default::default()
                },
                cx,
            )
        });
        let git_handle = self.window_handle;
        cx.subscribe(&git_history, move |_, event: &GitHistoryPanelEvent, cx| {
            match event {
                GitHistoryPanelEvent::CloseRequested => {
                    let actions = actions_for_git_close.clone();
                    let _ = cx.update_window(git_handle, |_, window, cx| {
                        actions.dispatch(
                            SetPanelSlotVisible {
                                slot: PanelSlot::MainBottom,
                                visible: false,
                            },
                            window,
                            cx,
                        );
                    });
                }
                GitHistoryPanelEvent::OpenCommit(id) => {
                    let actions = actions_for_git_log.clone();
                    let line_text: SharedString = format!("OpenCommit: {id}").into();
                    let _ = cx.update_window(git_handle, |_, window, cx| {
                        actions.dispatch(AppendLogAction { line: line_text }, window, cx);
                    });
                }
                GitHistoryPanelEvent::OpenFile { commit, path } => {
                    let actions = actions_for_git_log.clone();
                    let line_text: SharedString =
                        format!("OpenFile: {commit} -> {path}").into();
                    let _ = cx.update_window(git_handle, |_, window, cx| {
                        actions.dispatch(AppendLogAction { line: line_text }, window, cx);
                    });
                }
                _ => {}
            }
        })
        .detach();
        registrar.register_main_bottom(
            MainBottomPanel::new("git-history", "Git History", git_history)
                .icon(Icon::Workflow)
                .show_header(false)
                .order(0),
        );
        let actions_for_notif_close = ctx.actions.clone();
        let actions_for_notif_log = ctx.actions.clone();
        let notif_panel = cx.new(|cx| {
            let mut panel = NotificationPanel::with_config(
                NotificationPanelConfig {
                    background_visible: false,
                    ..Default::default()
                },
                cx,
            );
            panel.upsert(
                Some("demo:ready".into()),
                NotificationLevel::Success,
                "Workspace Ready",
                "All panels are loaded and connected via actions.",
                false,
                Vec::new(),
                cx,
            );
            panel.upsert(
                Some("demo:check".into()),
                NotificationLevel::Info,
                "Component Showcase",
                "Click the action below to test interactive notification callbacks.",
                false,
                vec![NotificationActionItem::new("mark-done", "Mark Done")],
                cx,
            );
            panel
        });
        let notif_weak = notif_panel.downgrade();
        let notif_handle = self.window_handle;
        cx.subscribe(&notif_panel, move |_, event: &NotificationPanelEvent, cx| {
            match event {
                NotificationPanelEvent::CloseRequested => {
                    let actions = actions_for_notif_close.clone();
                    let _ = cx.update_window(notif_handle, |_, window, cx| {
                        actions.dispatch(
                            SetPanelSlotVisible {
                                slot: PanelSlot::MainBottom,
                                visible: false,
                            },
                            window,
                            cx,
                        );
                    });
                }
                NotificationPanelEvent::ActionClicked {
                    notification_id,
                    action_id,
                } => {
                    let actions = actions_for_notif_log.clone();
                    let line: SharedString =
                        format!("NotificationAction: #{notification_id} -> {action_id}").into();
                    let _ = notif_weak.update(cx, |p, cx| {
                        p.upsert(
                            Some("demo:check".into()),
                            NotificationLevel::Success,
                            "Component Showcase Completed",
                            "Action callback verified.",
                            false,
                            Vec::new(),
                            cx,
                        );
                    });
                    let _ = cx.update_window(notif_handle, |_, window, cx| {
                        actions.dispatch(AppendLogAction { line }, window, cx);
                    });
                }
                _ => {}
            }
        })
        .detach();
        registrar.register_main_bottom(
            MainBottomPanel::new("notifications", "Notifications", notif_panel)
                .icon(Icon::Bell)
                .show_header(false)
                .order(1),
        );
        let terminal = cx.new(|cx| {
            let mut panel = TerminalPanel::new(cwd, cx);
            // Example host extension: register custom element + icon button in top-right toolbar.
            panel.register_toolbar_item(
                TerminalToolbarItem::custom("cwd-pill", move |theme, _, _| {
                    let p = theme.palette();
                    div()
                        .px_2()
                        .py(px(1.))
                        .rounded(px(5.))
                        .bg(rgb(p.surface_subtle))
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .child(cwd_label.clone())
                        .into_any_element()
                })
                .order(0),
                cx,
            );
            panel.register_toolbar_item(
                TerminalToolbarItem::icon(
                    "hide-terminal",
                    Icon::Close,
                    "隐藏终端（保持后台运行）",
                    move |window, cx| {
                        actions_for_hide.dispatch(
                            SetPanelSlotVisible {
                                slot: PanelSlot::MainBottom,
                                visible: false,
                            },
                            window,
                            cx,
                        );
                    },
                )
                .order(100),
                cx,
            );
            panel
        });
        let handle = self.window_handle;
        cx.subscribe(
            &terminal,
            move |_, event: &TerminalPanelEvent, cx| match event {
                TerminalPanelEvent::AllTabsClosed => {
                    let actions = actions_for_all_closed.clone();
                    let _ = cx.update_window(handle, |_, window, cx| {
                        actions.dispatch(
                            SetPanelSlotVisible {
                                slot: PanelSlot::MainBottom,
                                visible: false,
                            },
                            window,
                            cx,
                        );
                    });
                }
                TerminalPanelEvent::OpenFile { path, line } => {
                    let suffix = line.map(|l| format!(":{l}")).unwrap_or_default();
                    let actions = actions_for_open_file.clone();
                    let line_text: SharedString = format!(
                        "OpenFile: {}{}",
                        gpui_glint::paths::display_path(path),
                        suffix
                    )
                    .into();
                    let _ = cx.update_window(handle, |_, window, cx| {
                        actions.dispatch(AppendLogAction { line: line_text }, window, cx);
                    });
                }
                _ => {}
            },
        )
        .detach();
        registrar.register_main_bottom(
            MainBottomPanel::new("terminal", "Terminal", terminal)
                .icon(Icon::Shell)
                .show_header(false)
                .order(-1),
        );
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-console", "Toggle Console", Icon::Shell)
                .group(IconSidebarGroup::tools())
                .toggle_slot(PanelSlot::MainBottom),
        );
        registrar.register_command(
            LayoutCommand::new("view.toggle-bottom", "Toggle Activity Console")
                .group("View")
                .category("Layout")
                .keywords("console activity bottom terminal 控制台 底部")
                .icon(Icon::Shell)
                .shortcut(Shortcut::primary("j"))
                .action(TogglePanelSlot {
                    slot: PanelSlot::MainBottom,
                }),
        );
    }
}

// ---------------------------------------------------------------------------
// Feature 4: Inspector (MainRightPanel + StatusBar + TopBar controls)
// ---------------------------------------------------------------------------

struct InspectorView {
    active_title: SharedString,
    remote_status: SharedString,
}

impl Render for InspectorView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        div()
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(12.))
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("Selected Note"),
            )
            .child(div().text_color(rgb(p.text)).child(self.active_title.clone()))
            .child(
                div()
                    .mt_2()
                    .text_color(rgb(p.text_muted))
                    .child(self.remote_status.clone()),
            )
    }
}

struct AboutDialogView {
    actions: ActionDispatcher,
}

impl Render for AboutDialogView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let actions = self.actions.clone();
        div()
            .w_full()
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("About IslandLayout Overlays"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child("This modal dialog is registered via OverlayPanel::modal and opened/closed strictly through GPUI Actions. Press Escape or click outside to dismiss."),
            )
            .child(
                div()
                    .pt_2()
                    .flex()
                    .justify_end()
                    .child(
                        Button::new("Close")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .id("about-dialog-close")
                            .on_click(move |_, window, cx| {
                                actions.dispatch(CloseOverlay::new("about-dialog"), window, cx);
                            }),
                    ),
            )
    }
}

struct NotePickerPopoverView {
    items: Vec<(i64, String)>,
    actions: ActionDispatcher,
}

impl Render for NotePickerPopoverView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = gpui_glint::theme::active_theme(cx).palette();
        div()
            .w_full()
            .p_1p5()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text_muted))
                    .child("Switch Note"),
            )
            .children(self.items.iter().map(|(id, title)| {
                let id = *id;
                let title = title.clone();
                let actions = self.actions.clone();
                div()
                    .id(("picker-note", id as usize))
                    .px_2()
                    .py_1p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(p.text))
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .on_click(move |_, window, cx| {
                        actions.dispatch(SelectNoteAction { id }, window, cx);
                        actions.dispatch(CloseOverlay::new("note-picker"), window, cx);
                    })
                    .child(title)
            }))
    }
}

struct InspectorContributor;

impl IslandViewContributor for InspectorContributor {
    fn contributor_id(&self) -> &'static str {
        "inspector"
    }

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        ctx: &IslandViewContext,
        cx: &mut App,
    ) {
        let view = cx.new(|_| InspectorView {
            active_title: "None".into(),
            remote_status: "Waiting for action...".into(),
        });
        registrar.on_entity_action(&view, |this, action: &NoteLoadedAction, _, cx| {
            this.active_title = action.title.clone();
            this.remote_status = action.remote_status.clone();
            cx.notify();
        });
        let picker_items = ctx
            .services
            .database()
            .and_then(|db| {
                futures::executor::block_on(db.query("SELECT id, title FROM notes".into(), vec![]))
                    .ok()
            })
            .map(|res| {
                res.rows
                    .into_iter()
                    .filter_map(|row| Some((row.get_i64("id")?, row.get_str("title")?.to_owned())))
                    .collect()
            })
            .unwrap_or_default();
        let about_dialog = cx.new(|_| AboutDialogView {
            actions: ctx.actions.clone(),
        });
        let note_picker = cx.new(|_| NotePickerPopoverView {
            items: picker_items,
            actions: ctx.actions.clone(),
        });
        registrar.register_overlay(OverlayPanel::modal("about-dialog", about_dialog).width(420.0));
        registrar.register_overlay(
            OverlayPanel::popover("note-picker", note_picker)
                .width(240.0)
                .placement(OverlayPlacement::AboveLeft),
        );

        let status_view = view.clone();
        let actions_for_picker = ctx.actions.clone();
        registrar.register_main_right(
            MainRightPanel::new("inspector", "Inspector", view).icon(Icon::Sidebar),
        );
        registrar.register_statusbar(StatusBarItem::custom(
            "status-active",
            StatusBarAlign::Left,
            move |theme, _, cx| {
                let title = status_view.read(cx).active_title.clone();
                let actions = actions_for_picker.clone();
                let p = theme.palette();
                div()
                    .id("status-note-picker-trigger")
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap_1()
                    .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                        cx.stop_propagation();
                        actions.dispatch(
                            ToggleOverlay::anchored("note-picker", event.position),
                            window,
                            cx,
                        );
                    })
                    .child(format!("Active: {title}"))
                    .child(Icon::ChevronUp.render(10.))
                    .into_any_element()
            },
        ));
        registrar.register_statusbar(StatusBarItem::custom(
            "status-services",
            StatusBarAlign::Right,
            |_, _, _| div().child("DB + Network ready").into_any_element(),
        ));

        let actions_for_palette = ctx.actions.clone();
        let actions_for_dialog = ctx.actions.clone();
        let actions_for_anim = ctx.actions.clone();
        let actions_for_theme = ctx.actions.clone();
        let actions_for_right = ctx.actions.clone();
        let anim_enabled = Arc::new(Mutex::new(true));
        registrar.register_topbar(TopBarItem::custom(
            "topbar-actions",
            TopBarAlign::Right,
            move |theme, _, _| {
                let ap = actions_for_palette.clone();
                let ad = actions_for_dialog.clone();
                let aa = actions_for_anim.clone();
                let anim_flag = anim_enabled.clone();
                let at = actions_for_theme.clone();
                let ar = actions_for_right.clone();
                let anim_label = if *anim_enabled.lock().unwrap() {
                    "Anim: On"
                } else {
                    "Anim: Off"
                };
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("Commands")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .id("btn-open-commands")
                            .on_click(move |_, window, cx| {
                                ap.dispatch(ToggleCommandPalette, window, cx);
                            }),
                    )
                    .child(
                        Button::new(anim_label)
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .id("btn-toggle-animations")
                            .on_click(move |_, window, cx| {
                                let next = {
                                    let mut guard = anim_flag.lock().unwrap();
                                    *guard = !*guard;
                                    *guard
                                };
                                aa.dispatch(SetAnimationsEnabled { enabled: next }, window, cx);
                            }),
                    )
                    .child(
                        Button::new("Dialog")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .id("btn-open-dialog")
                            .on_click(move |_, window, cx| {
                                ad.dispatch(ToggleOverlay::modal("about-dialog"), window, cx);
                            }),
                    )
                    .child(
                        Button::new("Inspector")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .id("btn-toggle-inspector")
                            .on_click(move |_, window, cx| {
                                ar.dispatch(
                                    TogglePanelSlot {
                                        slot: PanelSlot::MainRight,
                                    },
                                    window,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("Theme")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Mini)
                            .theme(theme)
                            .render()
                            .id("btn-toggle-theme")
                            .on_click(move |_, window, cx| {
                                at.dispatch(ToggleThemeAction, window, cx);
                            }),
                    )
                    .into_any_element()
            },
        ));
        registrar.register_icon_sidebar(
            IconSidebarItem::new("rail-theme", "Toggle Theme", Icon::HalfCircle)
                .group(IconSidebarGroup::footer())
                .on_select_action(ToggleThemeAction),
        );
        registrar.register_command(
            LayoutCommand::new("view.toggle-right", "Toggle Inspector")
                .group("View")
                .category("Layout")
                .keywords("inspector right panel 检查器 右侧")
                .icon(Icon::Sidebar)
                .shortcut(Shortcut::primary_alt("b"))
                .action(TogglePanelSlot {
                    slot: PanelSlot::MainRight,
                }),
        );
        registrar.register_command(
            LayoutCommand::new("view.toggle-theme", "Toggle Light / Dark Theme")
                .group("Appearance")
                .category("System")
                .keywords("theme light dark 主题 明暗")
                .icon(Icon::HalfCircle)
                .shortcut(Shortcut::primary_shift("t"))
                .action(ToggleThemeAction),
        );
        registrar.register_command(
            LayoutCommand::new("dialog.about", "Open About Dialog")
                .group("Help")
                .category("Overlay")
                .keywords("about dialog modal 弹窗 关于")
                .icon(Icon::Box)
                .shortcut(Shortcut::primary(","))
                .action(ToggleOverlay::modal("about-dialog")),
        );
    }
}

struct DemoHost {
    layout: Entity<IslandLayout>,
    _theme: Arc<Mutex<ThemePreset>>,
}

impl Render for DemoHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.layout.clone()
    }
}

fn main() {
    gpui_platform::application()
        .with_assets(GlintAssets)
        .run(|cx: &mut App| {
            bind_text_entry_keys(cx);
            bind_prompt_editor_keys(cx);
            bind_terminal_keys(cx);
            let mut config = IslandLayoutConfig::default();
            config.theme = Some(ThemePreset::JetBrainsDark);
            let mut options = config.window_options(
                "IslandLayout Demo",
                WindowBounds::Windowed(Bounds::centered(None, size(px(1280.), px(780.)), cx)),
            );
            options.window_min_size = Some(size(px(900.), px(600.)));

            cx.open_window(options, |window, cx| {
                    let services = ServiceRegistry::new();
                    services.register_database(Arc::new(InMemoryDatabaseService::seeded()));
                    services.register_network(Arc::new(MockNetworkService));

                    let theme = Arc::new(Mutex::new(ThemePreset::JetBrainsDark));
                    gpui_glint::desktop::set_active_theme(cx, ThemePreset::JetBrainsDark);

                    let layout = cx.new(|cx| {
                        let mut view = IslandLayout::with_config(config, services, cx);
                        view.register_view(
                            ExplorerContributor {
                                window_handle: window.window_handle(),
                            },
                            cx,
                        );
                        view.register_view(DetailWorkspaceContributor, cx);
                        view.register_view(
                            ActivityConsoleContributor {
                                window_handle: window.window_handle(),
                            },
                            cx,
                        );
                        view.register_view(InspectorContributor, cx);
                        view
                    });

                    let weak_layout = layout.downgrade();
                    let theme_ref = theme.clone();
                    let dispatcher = layout.read(cx).actions().clone();
                    dispatcher.on_action::<ToggleThemeAction>(move |_, _, cx| {
                        let next = {
                            let mut guard = theme_ref.lock().unwrap();
                            *guard = if *guard == ThemePreset::JetBrainsDark {
                                ThemePreset::JetBrainsLight
                            } else {
                                ThemePreset::JetBrainsDark
                            };
                            *guard
                        };
                        gpui_glint::desktop::set_active_theme(cx, next);
                        let _ = weak_layout.update(cx, |view, cx| {
                            view.set_theme(Some(next), cx);
                        });
                    });

                    dispatcher.dispatch(SelectNoteAction { id: 1 }, window, cx);
                    let focus = layout.read(cx).focus_handle(cx);
                    window.focus(&focus, cx);
                    cx.new(|_| DemoHost { layout, _theme: theme })
                },
            )
            .expect("failed to open island layout demo window");
            cx.activate(true);
        });
}
