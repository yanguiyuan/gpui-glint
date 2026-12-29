//! Application management in the shared workbench shell.
mod actions;
mod backend;
mod catalog;
mod detail;
mod doctor;
mod ecosystems;
mod jobs;
mod list_view;
mod proxy;
mod render;
mod row_view;
mod sidebar;
mod sources;
mod store;
mod workspace;

use backend::{Action, Inventory, MaintenanceOp, Manager, Operation, PathConflict, Row};
use catalog::{Category, Tool, catalog};
use gpui::{AppContext, Context, Entity, ListAlignment, ListState, px};
use gpui_glint::{
    components::{
        BackgroundTask, BackgroundTaskState, Icon, ScrollbarState, ShellRenderer, TextEntry,
    },
    theme::ThemePreset,
};
use sidebar::SidebarCounts;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Instant;
use store::{CustomFeed, StoreCatalog, StoreCategory, StoreEntry};
use workspace::WorkspaceReport;

pub use glint_plugin::ManagedApp;

enum ListItem {
    Row {
        row: Row,
        first: bool,
        last: bool,
        is_discover: bool,
    },
    StoreRow {
        entry: StoreEntry,
        row: Row,
    },
    SectionHeader(String),
    EcoQuickInstall {
        query: String,
        managers: Vec<Manager>,
    },
    BrewSearchBar {
        query: String,
    },
    BrewSearchLoading,
    #[cfg(target_os = "macos")]
    AppleXcodeCard,
}

type VisibleKey = (
    u64,
    u64,
    NavView,
    StoreCategory,
    Option<Manager>,
    SortMode,
    String,
    bool,
    usize,
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NavView {
    All,
    Store,
    Installed,
    Outdated,
    DesktopApps,
    EcosystemTools,
    OtherInstalled,
    Category(Category),
    Workspace,
    Sources,
    Doctor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortMode {
    Default,
    InstalledFirst,
    Name,
}

impl SortMode {
    fn label(self) -> &'static str {
        match self {
            Self::Default => "默认",
            Self::InstalledFirst => "已安装优先",
            Self::Name => "名称",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Default => Self::InstalledFirst,
            Self::InstalledFirst => Self::Name,
            Self::Name => Self::Default,
        }
    }
}

#[derive(Clone)]
pub(crate) enum JobTarget {
    Op(Operation),
    Maintenance(MaintenanceOp),
}

pub(crate) struct Job {
    pub(crate) id: usize,
    pub(crate) target: JobTarget,
    pub(crate) proxy_status: Option<String>,
    pub(crate) result: Option<Result<(), String>>,
    pub(crate) lines: VecDeque<String>,
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) started_at: Instant,
    pub(crate) finished_at: Option<Instant>,
}

impl Job {
    pub(crate) fn new_operation(id: usize, op: Operation) -> Self {
        let preview = op.preview();
        Self {
            id,
            target: JobTarget::Op(op),
            proxy_status: None,
            result: None,
            lines: VecDeque::from([format!("$ {preview}")]),
            scroll: Default::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            started_at: Instant::now(),
            finished_at: None,
        }
    }

    pub(crate) fn new_maintenance(id: usize, op: MaintenanceOp) -> Self {
        let preview = op.preview();
        Self {
            id,
            target: JobTarget::Maintenance(op),
            proxy_status: None,
            result: None,
            lines: VecDeque::from([format!("$ {preview}")]),
            scroll: Default::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            started_at: Instant::now(),
            finished_at: None,
        }
    }

    pub(crate) fn label(&self) -> String {
        match &self.target {
            JobTarget::Op(op) => {
                let row = &op.0;
                format!(
                    "{} {} · {} {}",
                    op.1.label(),
                    row.tool.name,
                    row.manager.short_name(),
                    match &op.1 {
                        Action::InstallVersion(v)
                        | Action::UseGlobalVersion(v)
                        | Action::RemoveMiseVersion(v) => v.as_str(),
                        _ => row.active_version().unwrap_or(&row.package),
                    }
                )
            }
            JobTarget::Maintenance(op) => op.label().to_string(),
        }
    }
}

pub(crate) struct CatalogCache {
    pub(crate) all_tools: Vec<Tool>,
    pub(crate) rows: Vec<Row>,
    pub(crate) counts: SidebarCounts,
    pub(crate) path_conflicts: Vec<PathConflict>,
    pub(crate) builtin_installed: usize,
    pub(crate) active_eco_managers: Vec<Manager>,
}

impl Default for CatalogCache {
    fn default() -> Self {
        Self {
            all_tools: Vec::new(),
            rows: Vec::new(),
            counts: SidebarCounts {
                all: 0,
                store: 0,
                sources: 0,
                installed: 0,
                outdated: 0,
                desktop_apps: 0,
                ecosystem_tools: 0,
                other_installed: 0,
                workspace_missing: 0,
                doctor_issues: 0,
                categories: Vec::new(),
            },
            path_conflicts: Vec::new(),
            builtin_installed: 0,
            active_eco_managers: Vec::new(),
        }
    }
}

/// Embeddable application manager with a host-provided shell and plugin catalog.
pub struct Applications {
    shell: ShellRenderer,
    theme: ThemePreset,
    tools: Vec<Tool>,
    inventory: Arc<Inventory>,
    cache: CatalogCache,
    cache_version: u64,
    visible_items: Vec<ListItem>,
    visible_key: Option<VisibleKey>,
    list_state: ListState,
    list_scrollbar: ScrollbarState,
    registry_search_cache: (String, Vec<Row>),
    search: Entity<TextEntry>,
    snapshot_input: Entity<TextEntry>,
    pending: Option<Operation>,
    pending_maintenance: Option<MaintenanceOp>,
    pending_batch: Option<Vec<Operation>>,
    scanning: bool,
    rescan: bool,
    checking_outdated: bool,
    auto_outdated_checked: bool,
    jobs: Vec<Job>,
    selected: Option<usize>,
    next_job: usize,
    nav_view: NavView,
    source_filter: Option<Manager>,
    sort_mode: SortMode,
    sidebar_open: bool,
    drawer_open: bool,
    drawer_tall: bool,
    inspected_tool: Option<String>,
    preferred_manager: HashMap<String, Manager>,
    remote_versions: HashMap<String, Result<Vec<String>, String>>,
    loading_versions: Option<String>,
    brew_search_query: String,
    brew_search_loading: bool,
    brew_search_results: Vec<Tool>,
    last_proxy_status: Option<String>,
    workspace_root: Option<PathBuf>,
    workspace_report: WorkspaceReport,
    snapshot_open: bool,
    snapshot_import_feedback: Option<String>,
    store_category: StoreCategory,
    store_catalog: StoreCatalog,
    store_version: u64,
    store_syncing: bool,
    store_error: Option<String>,
    curated_store: Vec<StoreEntry>,
    custom_feeds: Vec<CustomFeed>,
    feed_syncing: Option<String>,
    feed_feedback: Option<String>,
    tap_input: Entity<TextEntry>,
    tap_feedback: Option<String>,
    feed_input: Entity<TextEntry>,
    auto_store_sync_enabled: bool,
}

impl Applications {
    pub fn new(
        shell: ShellRenderer,
        theme: ThemePreset,
        plugins: Vec<ManagedApp>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut page = Self::with_inventory(shell, theme, plugins, Inventory::default(), cx);
        page.auto_outdated_checked = false;
        page.auto_store_sync_enabled = true;
        if let Some(cached) = store::load_cached_catalog() {
            page.store_catalog = cached;
            page.store_version = page.store_version.wrapping_add(1);
        }
        page.custom_feeds = store::load_custom_feeds();
        page.rebuild_cache();
        page.refresh(cx);
        page
    }

    fn with_inventory(
        shell: ShellRenderer,
        theme: ThemePreset,
        plugins: Vec<ManagedApp>,
        inventory: Inventory,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| TextEntry::new(cx, "搜索工具、版本、描述或来源", "").theme(theme));
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        let snapshot_input = cx.new(|cx| {
            TextEntry::new(cx, "输入如 node=22 python=3.13 或点击从剪贴板导入", "").theme(theme)
        });
        cx.observe(&snapshot_input, |_, _, cx| cx.notify()).detach();
        let tap_input = cx.new(|cx| TextEntry::new(cx, "例如 oven-sh/tap", "").theme(theme));
        cx.observe(&tap_input, |_, _, cx| cx.notify()).detach();
        let feed_input = cx.new(|cx| {
            TextEntry::new(cx, "https://example.com/apps.json 或 file:///path/to/apps.json", "")
                .theme(theme)
        });
        cx.observe(&feed_input, |_, _, cx| cx.notify()).detach();
        let mut page = Self {
            shell,
            theme,
            tools: catalog(plugins),
            inventory: Arc::new(inventory),
            cache: CatalogCache::default(),
            cache_version: 0,
            visible_items: Vec::new(),
            visible_key: None,
            list_state: ListState::new(0, ListAlignment::Top, px(240.)),
            list_scrollbar: ScrollbarState::default(),
            registry_search_cache: (String::new(), Vec::new()),
            search,
            snapshot_input,
            pending: None,
            pending_maintenance: None,
            pending_batch: None,
            scanning: false,
            rescan: false,
            checking_outdated: false,
            auto_outdated_checked: true,
            jobs: Vec::new(),
            selected: None,
            next_job: 0,
            nav_view: NavView::All,
            source_filter: None,
            sort_mode: SortMode::Default,
            sidebar_open: true,
            drawer_open: false,
            drawer_tall: false,
            inspected_tool: None,
            preferred_manager: HashMap::new(),
            remote_versions: HashMap::new(),
            loading_versions: None,
            brew_search_query: String::new(),
            brew_search_loading: false,
            brew_search_results: Vec::new(),
            last_proxy_status: None,
            workspace_root: None,
            workspace_report: WorkspaceReport::default(),
            snapshot_open: false,
            snapshot_import_feedback: None,
            store_category: StoreCategory::DevTools,
            store_catalog: StoreCatalog::default(),
            store_version: 0,
            store_syncing: false,
            store_error: None,
            curated_store: store::curated_entries(),
            custom_feeds: Vec::new(),
            feed_syncing: None,
            feed_feedback: None,
            tap_input,
            tap_feedback: None,
            feed_input,
            auto_store_sync_enabled: false,
        };
        page.rebuild_cache();
        page
    }

    fn rebuild_cache(&mut self) {
        let mut all_tools = self.tools.clone();
        all_tools.extend(self.inventory.extra_tools(&self.tools));
        let rows = self
            .inventory
            .rows_with_prefs(&all_tools, &self.preferred_manager);

        let installed_ids: HashSet<&str> = rows
            .iter()
            .filter(|r| r.version.is_some())
            .map(|r| r.tool.id.as_str())
            .collect();
        let outdated_tool_ids: HashSet<&str> = rows
            .iter()
            .filter(|r| r.outdated.is_some())
            .map(|r| r.tool.id.as_str())
            .collect();
        let desktop_apps = all_tools.iter().filter(|t| t.is_cask).count();
        let ecosystem_tools = all_tools
            .iter()
            .filter(|t| t.category == Category::EcosystemTools)
            .count();
        let other_installed = all_tools
            .iter()
            .filter(|t| t.is_extra && !t.is_cask && t.category != Category::EcosystemTools)
            .count();
        let categories: Vec<(Category, usize)> = Category::SIDEBAR_CATEGORIES
            .iter()
            .copied()
            .map(|cat| {
                let n = all_tools.iter().filter(|t| t.category == cat).count();
                (cat, n)
            })
            .filter(|(cat, n)| *n > 0 || matches!(cat, Category::Plugins))
            .collect();
        let path_conflicts = self.inventory.path_conflicts(&self.tools);
        let workspace_missing = self
            .workspace_report
            .requirements
            .iter()
            .filter(|r| !r.satisfied)
            .count();
        let doctor_issues = path_conflicts.len()
            + usize::from(self.inventory.has_mise() && !self.inventory.mise_shims_in_path)
            + usize::from(
                self.inventory
                    .formulas
                    .iter()
                    .any(|(_, v)| v.split_whitespace().count() > 1),
            );
        let builtin_installed = rows
            .iter()
            .filter(|r| r.version.is_some() && !r.tool.is_extra)
            .map(|r| r.tool.id.as_str())
            .collect::<HashSet<_>>()
            .len();
        let active_eco_managers: Vec<Manager> = Manager::ECOSYSTEM_ALL
            .iter()
            .copied()
            .filter(|&m| self.inventory.ecosystem_count(m) > 0)
            .collect();

        let custom_count: usize = self.custom_feeds.iter().map(|f| f.entries.len()).sum();
        let store_count = self.curated_store.len() + self.store_catalog.total_count() + custom_count;
        let sources_count = self.inventory.brew_taps.len() + self.custom_feeds.len();
        self.cache = CatalogCache {
            counts: SidebarCounts {
                all: all_tools.len(),
                store: store_count,
                sources: sources_count,
                installed: installed_ids.len(),
                outdated: outdated_tool_ids.len(),
                desktop_apps,
                ecosystem_tools,
                other_installed,
                workspace_missing,
                doctor_issues,
                categories,
            },
            all_tools,
            rows,
            path_conflicts,
            builtin_installed,
            active_eco_managers,
        };
        self.cache_version = self.cache_version.wrapping_add(1);
        self.registry_search_cache.0.clear();
        self.registry_search_cache.1.clear();
    }

    pub(crate) fn sync_store_catalog(&mut self, cx: &mut Context<Self>) {
        if self.store_syncing {
            return;
        }
        self.store_syncing = true;
        self.store_error = None;
        cx.notify();
        let task = cx.background_executor().spawn(async {
            let proxy = proxy::Proxy::detect();
            store::sync_homebrew_catalog(&proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.store_syncing = false;
                match res {
                    Ok(cat) => {
                        page.store_catalog = cat;
                        page.store_version = page.store_version.wrapping_add(1);
                        page.store_error = None;
                        page.rebuild_cache();
                    }
                    Err(e) => {
                        page.store_error = Some(format!("同步商店目录失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn clear_store_cache(&mut self, cx: &mut Context<Self>) {
        let _ = store::clear_cached_catalog();
        self.store_catalog = StoreCatalog::default();
        self.store_version = self.store_version.wrapping_add(1);
        self.rebuild_cache();
        cx.notify();
    }

    pub(crate) fn sync_custom_feed(&mut self, url: String, cx: &mut Context<Self>) {
        if self.feed_syncing.is_some() {
            return;
        }
        self.feed_syncing = Some(url.clone());
        self.feed_feedback = None;
        cx.notify();
        let fetch_url = url.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            store::fetch_custom_feed(&fetch_url, &proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.feed_syncing = None;
                match res {
                    Ok(feed) => {
                        let count = feed.entries.len();
                        let name = feed.name.clone();
                        if let Some(existing) = page
                            .custom_feeds
                            .iter_mut()
                            .find(|f| f.url == feed.url)
                        {
                            *existing = feed;
                        } else {
                            page.custom_feeds.push(feed);
                        }
                        let _ = store::save_custom_feeds(&page.custom_feeds);
                        page.store_version = page.store_version.wrapping_add(1);
                        page.feed_feedback = Some(format!("已同步「{name}」（{count} 项）"));
                        page.rebuild_cache();
                    }
                    Err(e) => {
                        if let Some(existing) =
                            page.custom_feeds.iter_mut().find(|f| f.url == url)
                        {
                            existing.last_error = Some(e.clone());
                            let _ = store::save_custom_feeds(&page.custom_feeds);
                        }
                        page.feed_feedback = Some(format!("订阅源同步失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn remove_custom_feed(&mut self, url: &str, cx: &mut Context<Self>) {
        self.custom_feeds.retain(|f| f.url != url);
        let _ = store::save_custom_feeds(&self.custom_feeds);
        self.store_version = self.store_version.wrapping_add(1);
        self.rebuild_cache();
        cx.notify();
    }


    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.search
            .update(cx, |field, cx| field.set_theme(theme, cx));
        self.snapshot_input
            .update(cx, |field, cx| field.set_theme(theme, cx));
        self.tap_input
            .update(cx, |field, cx| field.set_theme(theme, cx));
        self.feed_input
            .update(cx, |field, cx| field.set_theme(theme, cx));
        cx.notify();
    }

    pub fn sync_plugins(&mut self, plugins: Vec<ManagedApp>, cx: &mut Context<Self>) {
        let tools = catalog(plugins);
        if tools != self.tools {
            self.pending = None;
            self.tools = tools;
            self.rebuild_cache();
            cx.notify();
        }
    }

    pub fn set_workspace_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.workspace_root == root {
            return;
        }
        self.workspace_root = root;
        self.recompute_workspace_report();
        self.rebuild_cache();
        cx.notify();
    }

    pub fn background_tasks(&self) -> Vec<BackgroundTask> {
        self.jobs
            .iter()
            .map(|job| {
                let state = match &job.result {
                    None => BackgroundTaskState::Running,
                    Some(Ok(())) => BackgroundTaskState::Completed,
                    Some(Err(e)) if e == "已取消" => BackgroundTaskState::Cancelled,
                    Some(Err(_)) => BackgroundTaskState::Failed,
                };
                BackgroundTask {
                    id: job.id.to_string(),
                    label: job.label(),
                    detail: job
                        .proxy_status
                        .clone()
                        .unwrap_or_else(|| "准备中".into()),
                    group: "应用管理".into(),
                    icon: Icon::Download,
                    state,
                }
            })
            .collect()
    }

    pub fn focus_background_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(parsed) = id.parse::<usize>()
            && self.jobs.iter().any(|j| j.id == parsed)
        {
            self.selected = Some(parsed);
            self.drawer_open = true;
            cx.notify();
        }
    }

    /// Switches to the all-tools view (or online store if not in curated tools) and pre-fills
    /// the search box for a requested CLI tool (used by sibling workspaces such as `glint-review`).
    pub fn focus_tool_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let needle = query.trim().to_ascii_lowercase();
        let in_curated = !needle.is_empty()
            && self.tools.iter().any(|tool| {
                tool.id.to_ascii_lowercase().contains(&needle)
                    || tool.name.to_ascii_lowercase().contains(&needle)
                    || tool
                        .executable
                        .as_deref()
                        .is_some_and(|e| e.to_ascii_lowercase().contains(&needle))
            });
        self.nav_view = if in_curated || needle.is_empty() {
            NavView::All
        } else {
            NavView::Store
        };
        self.source_filter = None;
        self.search
            .update(cx, |entry, cx| entry.set_value(query.to_owned(), cx));
        self.visible_key = None;
        cx.notify();
    }

    fn recompute_workspace_report(&mut self) {
        self.workspace_report = match &self.workspace_root {
            Some(root) => workspace::scan_workspace(root, &self.inventory),
            None => WorkspaceReport::default(),
        };
    }


    #[cfg(target_os = "macos")]
    pub(crate) fn apple_buttons(&self) -> gpui::Div {
        use gpui::{ParentElement, Styled, div, prelude::*};
        use gpui_glint::components::{Button, ButtonKind, ButtonSize};
        let mut buttons = div().flex().flex_wrap().gap_2();
        for (name, url) in [
            (
                "Xcode · App Store",
                "macappstore://itunes.apple.com/app/id497799835",
            ),
            (
                "命令行工具 · 软件更新",
                "x-apple.systempreferences:com.apple.Software-Update-Settings.extension",
            ),
        ] {
            buttons = buttons.child(
                Button::new(name)
                    .kind(ButtonKind::Tinted)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(move |_, _, cx| cx.open_url(url)),
            );
        }
        buttons
    }
}
