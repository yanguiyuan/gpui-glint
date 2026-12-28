//! Application management in the shared workbench shell.
mod backend;
mod catalog;
mod detail;
mod doctor;
mod ecosystems;
mod jobs;
mod proxy;
mod sidebar;
mod sources;
mod store;
mod workspace;

use backend::{Action, Inventory, MaintenanceOp, Manager, Operation, PathConflict, Row};
use catalog::{Category, Tool, catalog, tool_icon};
use gpui::{
    AppContext, Context, Entity, IntoElement, ListAlignment, ListState, Render, Window, div,
    prelude::*, px, rgb,
};
use gpui_glint::{
    components::{
        BackgroundTask, BackgroundTaskState, Button, ButtonKind, ButtonSize, Dialog, Icon,
        IndeterminateProgressBar, Scrollbar, ScrollbarState, SearchInput, ShellRenderer, TextEntry,
        WorkspaceSlots, WorkspaceStatusBar,
    },
    theme::ThemePreset,
};
use sidebar::SidebarCounts;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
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

    fn sync_visible_items(&mut self, query: &str) {
        let key: VisibleKey = (
            self.cache_version,
            self.store_version,
            self.nav_view,
            self.store_category,
            self.source_filter,
            self.sort_mode,
            query.to_string(),
            self.brew_search_loading,
            self.brew_search_results.len(),
        );
        if self.visible_key.as_ref() == Some(&key) {
            return;
        }
        let reset_scroll = self.visible_key.as_ref().is_none_or(|prev| {
            prev.2 != key.2 || prev.3 != key.3 || prev.4 != key.4 || prev.5 != key.5 || prev.6 != key.6
        });

        if self.nav_view == NavView::Store {
            let source_iter: Vec<&StoreEntry> = match self.store_category {
                StoreCategory::Popular => {
                    if !self.store_catalog.casks.is_empty() {
                        self.store_catalog.casks.iter().take(200).collect()
                    } else {
                        self.curated_store.iter().collect()
                    }
                }
                StoreCategory::AllCasks => self.store_catalog.casks.iter().collect(),
                StoreCategory::AllFormulae => self.store_catalog.formulae.iter().collect(),
                StoreCategory::CustomFeeds => self
                    .custom_feeds
                    .iter()
                    .flat_map(|f| f.entries.iter())
                    .collect(),
                cat => self
                    .curated_store
                    .iter()
                    .filter(|e| e.category == cat)
                    .chain(
                        self.custom_feeds
                            .iter()
                            .flat_map(|f| f.entries.iter())
                            .filter(|e| e.category == cat),
                    )
                    .collect(),
            };
            let mut items = Vec::with_capacity(source_iter.len().min(2000));
            for entry in source_iter {
                if !query.is_empty() {
                    let hay = format!(
                        "{} {} {} {} {}",
                        entry.name, entry.token, entry.description, entry.source_label, entry.id
                    )
                    .to_lowercase();
                    if !hay.contains(query) {
                        continue;
                    }
                }
                let row = self.inventory.resolve_store_entry(entry);
                items.push(ListItem::StoreRow {
                    entry: entry.clone(),
                    row,
                });
            }
            let new_len = items.len();
            self.visible_items = items;
            self.visible_key = Some(key);
            if reset_scroll {
                self.list_state = ListState::new(new_len, ListAlignment::Top, px(240.));
            } else {
                self.list_state.reset(new_len);
            }
            return;
        }

        let mut groups: Vec<&[Row]> = self
            .cache
            .rows
            .chunk_by(|a, b| a.tool.id == b.tool.id)
            .filter(|group| {
                let tool = &group[0].tool;
                let view_ok = match self.nav_view {
                    NavView::All => true,
                    NavView::Installed => group.iter().any(|r| r.version.is_some()),
                    NavView::Outdated => group.iter().any(|r| r.outdated.is_some()),
                    NavView::DesktopApps => tool.is_cask,
                    NavView::EcosystemTools => tool.category == Category::EcosystemTools,
                    NavView::OtherInstalled => {
                        tool.is_extra
                            && !tool.is_cask
                            && tool.category != Category::EcosystemTools
                    }
                    NavView::Category(cat) => tool.category == cat,
                    _ => true,
                };
                if !view_ok {
                    return false;
                }
                if let Some(sf) = self.source_filter
                    && !group.iter().any(|r| r.manager == sf)
                {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                group.iter().any(|row| {
                    let search = format!(
                        "{} {} {} {} {} {} {} {}",
                        row.tool.id,
                        row.tool.name,
                        row.tool.name.replace('.', ""),
                        row.tool.description,
                        row.package,
                        row.manager.name(),
                        row.tool.plugin.as_deref().unwrap_or_default(),
                        row.version.as_deref().unwrap_or_default()
                    );
                    search.to_lowercase().contains(query)
                })
            })
            .collect();

        match self.sort_mode {
            SortMode::Default => {}
            SortMode::InstalledFirst => {
                groups.sort_by_key(|g| {
                    let has_outdated = g.iter().any(|r| r.outdated.is_some());
                    let installed = g.iter().any(|r| r.version.is_some());
                    (
                        !has_outdated,
                        !installed,
                        g[0].tool.name.to_ascii_lowercase(),
                    )
                });
            }
            SortMode::Name => {
                groups.sort_by(|a, b| {
                    a[0].tool
                        .name
                        .to_ascii_lowercase()
                        .cmp(&b[0].tool.name.to_ascii_lowercase())
                });
            }
        }

        let mut items = Vec::with_capacity(groups.len() + 16);
        for group in groups {
            for (idx, row) in group.iter().enumerate() {
                items.push(ListItem::Row {
                    row: row.clone(),
                    first: idx == 0,
                    last: idx + 1 == group.len(),
                    is_discover: false,
                });
            }
        }

        if !query.is_empty()
            && matches!(
                self.nav_view,
                NavView::All | NavView::OtherInstalled | NavView::EcosystemTools
            )
        {
            if !self.registry_search_cache.1.is_empty() {
                items.push(ListItem::SectionHeader("mise 注册表更多结果".into()));
                for r in &self.registry_search_cache.1 {
                    items.push(ListItem::Row {
                        row: r.clone(),
                        first: true,
                        last: true,
                        is_discover: true,
                    });
                }
            }

            let eco_quick: Vec<Manager> = [
                Manager::Npm,
                Manager::Pnpm,
                Manager::Bun,
                Manager::Cargo,
                Manager::UvTool,
                Manager::Pipx,
            ]
            .into_iter()
            .filter(|&m| self.inventory.manager_path(m).is_some())
            .collect();
            if !eco_quick.is_empty() {
                items.push(ListItem::EcoQuickInstall {
                    query: query.to_string(),
                    managers: eco_quick,
                });
            }

            if self.inventory.has_brew() {
                items.push(ListItem::BrewSearchBar {
                    query: query.to_string(),
                });
                if self.brew_search_loading {
                    items.push(ListItem::BrewSearchLoading);
                } else if self.brew_search_query == query && !self.brew_search_results.is_empty() {
                    let brew_rows = self.inventory.rows(&self.brew_search_results);
                    for r in brew_rows {
                        items.push(ListItem::Row {
                            row: r,
                            first: true,
                            last: true,
                            is_discover: true,
                        });
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        if !query.is_empty()
            && "xcode apple app store command line tools 命令行工具 软件更新".contains(query)
        {
            items.push(ListItem::AppleXcodeCard);
        }

        let new_len = items.len();
        self.visible_items = items;
        self.visible_key = Some(key);
        if reset_scroll {
            self.list_state = ListState::new(new_len, ListAlignment::Top, px(240.));
        } else {
            self.list_state.reset(new_len);
        }
    }

    fn render_list_item(&self, index: usize, cx: &mut Context<Self>) -> gpui::AnyElement {
        let Some(item) = self.visible_items.get(index) else {
            return div().into_any_element();
        };
        let t = self.theme.tokens();
        match item {
            ListItem::Row {
                row,
                first,
                last,
                is_discover,
            } => self
                .row(row.clone(), *first, *last, *is_discover, cx)
                .into_any_element(),
            ListItem::StoreRow { entry, row } => self.render_store_row(entry, row, cx),
            ListItem::SectionHeader(title) => div()
                .w_full()
                .px_2p5()
                .pt_3()
                .pb_1()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(t.text_muted))
                .child(title.clone())
                .into_any_element(),
            ListItem::EcoQuickInstall { query, managers } => {
                let mut quick_btns = div().flex().flex_wrap().gap_1p5();
                for &mgr in managers {
                    let pkg = query.clone();
                    let tool = Tool {
                        id: format!("{}:{}", mgr.short_name().to_lowercase(), pkg),
                        name: pkg.clone(),
                        description: format!("通过 {} 安装全局工具", mgr.name()),
                        category: Category::EcosystemTools,
                        homepage: None,
                        executable: None,
                        plugin: None,
                        winget: None,
                        brew: None,
                        is_cask: false,
                        is_extra: true,
                    };
                    let row = Row {
                        tool,
                        manager: mgr,
                        package: pkg,
                        version: None,
                        active_ver: None,
                        outdated: None,
                        old_versions: Vec::new(),
                        local_versions: Vec::new(),
                        available: true,
                        mise_slots: Vec::new(),
                        bin_path: None,
                    };
                    let op = Operation(row, Action::Install);
                    quick_btns = quick_btns.child(
                        Button::new(format!("{} 安装", mgr.short_name()))
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-eco-quick-{:?}", mgr).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(op.clone());
                                cx.notify();
                            })),
                    );
                }
                div()
                    .w_full()
                    .px_2p5()
                    .pt_3()
                    .pb_2()
                    .border_t_1()
                    .border_color(rgb(t.border_subtle))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(rgb(t.text_muted))
                            .child(format!("直接通过生态源安装 \"{query}\"：")),
                    )
                    .child(quick_btns)
                    .into_any_element()
            }
            ListItem::BrewSearchBar { query } => {
                let q = query.clone();
                div()
                    .w_full()
                    .px_2p5()
                    .pt_3()
                    .pb_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text_muted))
                            .child("Homebrew 在线搜索 (Formula & Cask)"),
                    )
                    .child(
                        Button::new(if self.brew_search_loading {
                            "搜索中…"
                        } else {
                            "搜索 Homebrew"
                        })
                        .icon(Icon::Search)
                        .kind(ButtonKind::Tinted)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id("apps-brew-search")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.run_brew_search(q.clone(), cx);
                        })),
                    )
                    .into_any_element()
            }
            ListItem::BrewSearchLoading => div()
                .w_full()
                .px_2p5()
                .py_2()
                .child(IndeterminateProgressBar::new("apps-brew-search-bar").theme(self.theme))
                .into_any_element(),
            #[cfg(target_os = "macos")]
            ListItem::AppleXcodeCard => {
                let [xcode, clt] = &self.inventory.apple_versions;
                div()
                    .w_full()
                    .p_2()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!(
                                "Xcode  {}",
                                xcode.as_deref().unwrap_or("未检测到")
                            )))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(t.text_muted))
                                    .child(format!(
                                        "Command Line Tools  {}",
                                        clt.as_deref().unwrap_or("未检测到")
                                    )),
                            ),
                    )
                    .child(self.apple_buttons())
                    .into_any_element()
            }
        }
    }

    fn render_store_row(
        &self,
        entry: &StoreEntry,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let t = self.theme.tokens();
        let installed = row.version.is_some();
        let (mgr_bg, mgr_fg) = match row.manager {
            Manager::BrewCask => (t.surface_subtle, t.text_secondary),
            Manager::Brew => (t.warning_tint, t.warning),
            Manager::Scoop | Manager::Flatpak | Manager::Mas => (t.success_tint, t.success),
            _ => (t.accent_tint, t.accent),
        };
        let icon = if entry.cask.is_some() {
            Icon::Folders
        } else {
            Icon::Box
        };
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_size(px(11.))
            .text_color(rgb(t.text_muted))
            .when_some(entry.rank, |d, r| {
                d.child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(t.accent_tint))
                        .text_color(rgb(t.accent))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(format!("#{r}")),
                )
            })
            .child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(mgr_bg))
                    .text_color(rgb(mgr_fg))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(row.manager.short_name()),
            )
            .child(div().truncate().child(row.package.clone()));
        if installed {
            meta = meta.child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(if row.outdated.is_some() {
                        t.warning_tint
                    } else {
                        t.success_tint
                    }))
                    .text_color(rgb(if row.outdated.is_some() {
                        t.warning
                    } else {
                        t.success
                    }))
                    .child(if let Some(latest) = &row.outdated {
                        format!("{} → {latest}", row.active_version().unwrap_or(""))
                    } else {
                        format!("已安装 {}", row.active_version().unwrap_or(""))
                    }),
            );
        } else if let Some(v) = &entry.version {
            meta = meta.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(v.clone()),
            );
        }
        if let Some(cnt) = entry.install_count {
            meta = meta.child(
                div()
                    .text_color(rgb(t.text_muted))
                    .child(format!("30天安装 {cnt}")),
            );
        }

        let mut actions = div().flex_shrink_0().flex().items_center().gap_1p5();
        if let Some(url) = &entry.homepage {
            let url = url.clone();
            actions = actions.child(
                Button::new("")
                    .icon(Icon::External)
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Mini)
                    .theme(self.theme)
                    .render()
                    .id(gpui::ElementId::Name(
                        format!("apps-store-url-{}", entry.id).into(),
                    ))
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        if let Some(job) = self.active(row) {
            let id = job.id;
            actions = actions.child(
                Button::new(format!("{}中 · 日志", job.label_action()))
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .kind(ButtonKind::Tinted)
                    .render()
                    .id(("apps-store-job", id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.drawer_open = true;
                        cx.notify();
                    })),
            );
        } else if row.available {
            if installed {
                let up_op = Operation(row.clone(), Action::Update);
                let rm_op = Operation(row.clone(), Action::Remove);
                actions = actions
                    .child(
                        Button::new("更新")
                            .kind(if row.outdated.is_some() {
                                ButtonKind::Primary
                            } else {
                                ButtonKind::Tinted
                            })
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-store-up-{}", entry.id).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(up_op.clone());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("卸载")
                            .kind(ButtonKind::DangerTinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .id(gpui::ElementId::Name(
                                format!("apps-store-rm-{}", entry.id).into(),
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending = Some(rm_op.clone());
                                cx.notify();
                            })),
                    );
            } else {
                let inst_op = Operation(row.clone(), Action::Install);
                let eid = entry.id.clone();
                actions = actions.child(
                    Button::new("安装")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("apps-store-inst-{eid}").into(),
                        ))
                        .debug_selector(move || format!("apps-store-inst-{eid}"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pending = Some(inst_op.clone());
                            cx.notify();
                        })),
                );
            }
        } else {
            actions = actions.child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(format!("需要 {}", row.manager.short_name())),
            );
        }

        let card_id = format!("apps-store-row-{}", entry.id);
        let debug_id = card_id.clone();
        div()
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .pt(px(2.))
            .child(
                div()
                    .id(gpui::ElementId::Name(card_id.into()))
                    .debug_selector(move || debug_id.clone())
                    .w_full()
                    .min_w_0()
                    .rounded(px(9.))
                    .px_2p5()
                    .py_2()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .hover(|s| s.bg(rgb(t.surface_hover)))
                    .child(
                        div()
                            .size(px(34.))
                            .flex_shrink_0()
                            .rounded(px(9.))
                            .bg(rgb(t.surface_subtle))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon.render(18.).text_color(rgb(t.accent))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(entry.name.clone()),
                                    )
                                    .when(!entry.description.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(11.5))
                                                .text_color(rgb(t.text_muted))
                                                .child(entry.description.clone()),
                                        )
                                    }),
                            )
                            .child(meta),
                    )
                    .child(actions),
            )
            .child(
                div()
                    .mx_2p5()
                    .mt(px(2.))
                    .h(px(1.))
                    .bg(rgb(t.border_subtle)),
            )
            .into_any_element()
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

    fn recompute_workspace_report(&mut self) {
        self.workspace_report = match &self.workspace_root {
            Some(root) => workspace::scan_workspace(root, &self.inventory),
            None => WorkspaceReport::default(),
        };
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.scanning {
            self.rescan = true;
            return;
        }
        self.scanning = true;
        cx.notify();
        let task = cx.background_executor().spawn(async { Inventory::scan() });
        cx.spawn(async move |weak, cx| {
            let mut inventory = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.scanning = false;
                if std::mem::take(&mut page.rescan) {
                    page.refresh(cx);
                } else {
                    inventory.outdated = page.inventory.outdated.clone();
                    page.inventory = Arc::new(inventory);
                    page.recompute_workspace_report();
                    page.rebuild_cache();
                    let should_check = !page.auto_outdated_checked
                        && (page.inventory.has_mise()
                            || page.inventory.has_brew()
                            || page.inventory.has_winget()
                            || page.inventory.paths.npm.is_some());
                    if should_check {
                        page.auto_outdated_checked = true;
                        page.check_outdated(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn check_outdated(&mut self, cx: &mut Context<Self>) {
        if self.checking_outdated {
            return;
        }
        self.checking_outdated = true;
        cx.notify();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            let status = proxy.status.clone();
            let outdated = Inventory::check_outdated_with_paths(&paths, &proxy);
            (outdated, status)
        });
        cx.spawn(async move |weak, cx| {
            let (outdated, status) = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.checking_outdated = false;
                page.last_proxy_status = Some(status);
                page.inventory = Arc::new(page.inventory.with_outdated(outdated));
                page.rebuild_cache();
                cx.notify();
            });
        })
        .detach();
    }

    fn detect_proxy_now(&mut self, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async { proxy::Proxy::detect().status });
        cx.spawn(async move |weak, cx| {
            let status = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.last_proxy_status = Some(status);
                cx.notify();
            });
        })
        .detach();
    }

    fn load_remote_versions(&mut self, tool_id: String, cx: &mut Context<Self>) {
        if self.loading_versions.as_deref() == Some(tool_id.as_str()) {
            return;
        }
        self.loading_versions = Some(tool_id.clone());
        cx.notify();
        let tid = tool_id.clone();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            Inventory::list_remote_versions_with_paths(&paths, &tid, &proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                if page.loading_versions.as_deref() == Some(tool_id.as_str()) {
                    page.loading_versions = None;
                }
                page.remote_versions.insert(tool_id, res);
                cx.notify();
            });
        })
        .detach();
    }

    fn run_brew_search(&mut self, query: String, cx: &mut Context<Self>) {
        let q = query.trim().to_string();
        if q.is_empty() || self.brew_search_loading {
            return;
        }
        self.brew_search_query = q.clone();
        self.brew_search_loading = true;
        self.brew_search_results.clear();
        cx.notify();
        let paths = self.inventory.paths.clone();
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            Inventory::search_brew_with_paths(&paths, &q, &proxy)
        });
        cx.spawn(async move |weak, cx| {
            let res = task.await;
            let _ = weak.update(cx, |page, cx| {
                page.brew_search_loading = false;
                if let Ok(items) = res {
                    page.brew_search_results = items;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_snapshot_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let specs = workspace::parse_import_spec(text);
        if specs.is_empty() {
            self.snapshot_import_feedback = Some("未解析到有效条目，请检查格式".into());
            cx.notify();
            return;
        }
        let mut ops = Vec::new();
        let mut skipped = 0;
        for (tool_id, ver) in specs {
            let can_mise = self.inventory.has_mise() && self.inventory.registry.contains(&tool_id);
            if !can_mise {
                skipped += 1;
                continue;
            }
            let tool = self
                .tools
                .iter()
                .find(|t| t.id == tool_id)
                .cloned()
                .unwrap_or_else(|| Tool {
                    id: tool_id.clone(),
                    name: tool_id.clone(),
                    description: "快照导入的工具".into(),
                    category: Category::OtherInstalled,
                    homepage: None,
                    executable: Some(tool_id.clone()),
                    plugin: None,
                    winget: None,
                    brew: None,
                    is_cask: false,
                    is_extra: true,
                });
            let row = Row {
                tool,
                manager: Manager::Mise,
                package: tool_id,
                version: None,
                active_ver: None,
                outdated: None,
                old_versions: Vec::new(),
                local_versions: Vec::new(),
                available: true,
                mise_slots: Vec::new(),
                bin_path: None,
            };
            let action = if ver == "latest" {
                Action::Install
            } else {
                Action::InstallVersion(ver)
            };
            ops.push(Operation(row, action));
        }
        if ops.is_empty() {
            self.snapshot_import_feedback =
                Some(format!("跳过 {skipped} 项（当前 mise 注册表不可用）"));
            cx.notify();
            return;
        }
        let count = ops.len();
        self.snapshot_open = false;
        self.pending_batch = Some(ops);
        self.snapshot_import_feedback =
            Some(format!("已准备 {count} 项安装（跳过 {skipped} 项）"));
        cx.notify();
    }

    fn active(&self, row: &Row) -> Option<&Job> {
        self.jobs.iter().find(|job| {
            job.result.is_none()
                && matches!(&job.target, JobTarget::Op(op) if op.0.same_target(row))
        })
    }

    fn cancel_job(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(job) = self.jobs.iter().find(|j| j.id == id && j.result.is_none()) {
            job.cancel.store(true, Ordering::Relaxed);
            cx.notify();
        }
    }

    fn retry_target(&mut self, target: JobTarget, cx: &mut Context<Self>) {
        match target {
            JobTarget::Op(op) => self.run(op, cx),
            JobTarget::Maintenance(op) => self.run_maintenance(op, cx),
        }
    }

    fn spawn_job(&mut self, job: Job, cx: &mut Context<Self>) {
        let id = job.id;
        let cancel = job.cancel.clone();
        let target = job.target.clone();
        let inv_snapshot = self.inventory.clone();
        let paths = self.inventory.paths.clone();
        self.selected = Some(id);
        self.drawer_open = true;
        if self.jobs.len() >= 16
            && let Some(idx) = self.jobs.iter().position(|j| j.result.is_some())
        {
            self.jobs.remove(idx);
        }
        self.jobs.push(job);
        cx.notify();

        let (tx, rx) = async_channel::bounded(128);
        let task = cx.background_executor().spawn(async move {
            let proxy = proxy::Proxy::detect();
            let _ = tx.send(proxy.status.clone()).await;
            match target {
                JobTarget::Op(op) => inv_snapshot.execute_cancellable(&op, tx, &proxy, cancel),
                JobTarget::Maintenance(op) => {
                    Inventory::execute_maintenance_with_paths(&paths, &op, tx, &proxy, cancel)
                }
            }
        });
        cx.spawn(async move |weak, cx| {
            let status = rx.recv().await.ok();
            let _ = weak.update(cx, |page, cx| {
                if let Some(s) = &status {
                    page.last_proxy_status = Some(s.clone());
                }
                if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                    job.proxy_status = status;
                }
                cx.notify();
            });
            while let Ok(first) = rx.recv().await {
                let _ = weak.update(cx, |page, cx| {
                    let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) else {
                        return;
                    };
                    let follow = job.scroll.max_offset().y + job.scroll.offset().y <= px(2.);
                    for line in std::iter::once(first)
                        .chain(std::iter::from_fn(|| rx.try_recv().ok()).take(128))
                    {
                        if job.lines.len() == 150 {
                            job.lines.pop_front();
                        }
                        job.lines.push_back(line);
                    }
                    if follow {
                        job.scroll.scroll_to_bottom();
                    }
                    cx.notify();
                });
            }
            let result = task.await;
            let _ = weak.update(cx, |page, cx| {
                if let Some(job) = page.jobs.iter_mut().find(|j| j.id == id) {
                    job.result = Some(result);
                    job.finished_at = Some(Instant::now());
                }
                page.refresh(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn run(&mut self, op: Operation, cx: &mut Context<Self>) {
        self.pending = None;
        if self.active(&op.0).is_some() {
            return;
        }
        self.next_job += 1;
        let id = self.next_job;
        self.jobs.retain(|job| {
            job.result.is_none()
                || !matches!(&job.target, JobTarget::Op(existing) if existing.0 == op.0)
        });
        let job = Job::new_operation(id, op);
        self.spawn_job(job, cx);
    }

    fn run_maintenance(&mut self, op: MaintenanceOp, cx: &mut Context<Self>) {
        self.pending_maintenance = None;
        self.next_job += 1;
        let id = self.next_job;
        let job = Job::new_maintenance(id, op);
        self.spawn_job(job, cx);
    }

    fn row(
        &self,
        row: Row,
        first: bool,
        last: bool,
        is_discover: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = self.theme.tokens();
        let icon = tool_icon(&row.tool);
        let inspected = self.inspected_tool.as_deref() == Some(row.tool.id.as_str());
        let tool_id = row.tool.id.clone();

        let (mgr_bg, mgr_fg) = match row.manager {
            Manager::Mise | Manager::WinGet => (t.accent_tint, t.accent),
            Manager::Brew | Manager::Cargo => (t.warning_tint, t.warning),
            Manager::BrewCask => (t.surface_subtle, t.text_secondary),
            Manager::Scoop
            | Manager::Flatpak
            | Manager::Mas
            | Manager::Npm
            | Manager::Pnpm
            | Manager::Bun => (t.success_tint, t.success),
            Manager::UvTool | Manager::Pipx | Manager::Go => (t.accent_tint, t.accent),
        };

        let conflict = row.manager == Manager::Mise
            && row.version.is_some()
            && self
                .inventory
                .resolved_bins
                .get(&row.tool.id)
                .is_some_and(|b| b.origin != backend::BinaryOrigin::Mise);

        let mut source = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1p5()
            .text_size(px(11.))
            .text_color(rgb(t.text_muted))
            .child(
                div()
                    .px_1p5()
                    .py(px(1.))
                    .rounded(px(4.))
                    .bg(rgb(mgr_bg))
                    .text_color(rgb(mgr_fg))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(row.manager.short_name()),
            )
            .child(div().truncate().child(row.package.clone()));

        if let Some(id) = &row.tool.plugin {
            source = source.child(
                div()
                    .px_1()
                    .rounded(px(4.))
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(format!("插件 {id}")),
            );
        }

        if let Some(latest) = &row.outdated {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(format!(
                        "{} → {}",
                        row.active_version().unwrap_or(""),
                        latest
                    )),
            );
        } else if let Some(active) = row.active_version() {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.success_tint))
                    .text_color(rgb(t.success))
                    .child(active.to_owned()),
            );
        }

        if !row.old_versions.is_empty() {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .child(format!("含 {} 个旧版本", row.old_versions.len())),
            );
        }

        if !row.local_versions.is_empty() && row.manager == Manager::Mise {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1()
                    .bg(rgb(t.surface_subtle))
                    .text_color(rgb(t.text_muted))
                    .child(format!("+{} 本地版本", row.local_versions.len())),
            );
        }

        if conflict {
            source = source.child(
                div()
                    .rounded(px(4.))
                    .px_1p5()
                    .py(px(1.))
                    .bg(rgb(t.warning_tint))
                    .text_color(rgb(t.warning))
                    .child("PATH 冲突"),
            );
        } else if row.version.is_none()
            && let Some(path) = self.inventory.external.get(&row.tool.id)
        {
            source = source.child(
                div()
                    .truncate()
                    .text_color(rgb(t.text_muted))
                    .child(format!("其他安装 {}", path.display())),
            );
        }

        let mut info = div().flex_1().min_w_0().flex().flex_col().gap(px(3.));
        if first {
            info = info.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(row.tool.name.clone()),
                    )
                    .when(!row.tool.description.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(rgb(t.text_muted))
                                .child(row.tool.description.clone()),
                        )
                    }),
            );
        }
        info = info.child(source);

        let prefix = if is_discover { "apps-discover" } else { "apps" };
        let clickable_body = div()
            .id(gpui::ElementId::Name(
                format!(
                    "{prefix}-row-body-{}-{}-{}",
                    row.tool.id,
                    row.manager.short_name(),
                    row.package
                )
                .into(),
            ))
            .when(first && !is_discover, |d| {
                d.debug_selector(move || format!("apps-row-{}", tool_id))
            })
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_2p5()
            .child(div().w(px(34.)).flex_shrink_0().when(first, |d| {
                d.h(px(34.))
                    .rounded(px(9.))
                    .bg(rgb(if inspected && !is_discover {
                        t.surface
                    } else {
                        t.surface_subtle
                    }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon.render(18.).text_color(rgb(t.accent)))
            }))
            .child(info)
            .on_click(cx.listener({
                let tid = row.tool.id.clone();
                move |this, _, _, cx| {
                    if this.inspected_tool.as_deref() == Some(tid.as_str()) {
                        this.inspected_tool = None;
                    } else {
                        this.inspected_tool = Some(tid.clone());
                    }
                    cx.notify();
                }
            }));

        let selected = inspected && !is_discover;
        let line_id = format!(
            "{prefix}-row-card-{}-{}-{}-{}",
            row.tool.id,
            row.manager.short_name(),
            row.package,
            row.version.as_deref().unwrap_or_default()
        );
        let mut line = div()
            .id(gpui::ElementId::Name(line_id.into()))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .px_2p5()
            .when(first && last, |d| d.rounded(px(9.)))
            .when(first && !last, |d| d.rounded_t(px(9.)))
            .when(!first && last, |d| d.rounded_b(px(9.)))
            .when(selected, |d| {
                d.bg(rgb(t.accent_tint))
                    .hover(|s| s.bg(rgb(t.accent_tint_hover)))
            })
            .when(!selected, |d| {
                d.hover(|s| s.bg(rgb(t.surface_hover)))
            })
            .when(first, |d| d.pt_2())
            .when(!first, |d| d.pt_1())
            .when(last, |d| d.pb_2())
            .when(!last, |d| d.pb_1())
            .child(clickable_body);

        let wrap = |card: gpui::Stateful<gpui::Div>| {
            div()
                .w_full()
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .when(first, |d| d.pt(px(2.)))
                .child(card)
                .when(last && !selected, |d| {
                    d.child(
                        div()
                            .mx_2p5()
                            .mt(px(2.))
                            .h(px(1.))
                            .bg(rgb(t.border_subtle)),
                    )
                })
                .when(last && selected, |d| d.pb(px(3.)))
        };

        if let Some(job) = self.active(&row) {
            let id = job.id;
            line = line.child(
                Button::new(format!("{}中 · 日志", job.label_action()))
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .kind(ButtonKind::Tinted)
                    .render()
                    .id(("apps-show", id))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(id);
                        this.drawer_open = true;
                        cx.notify();
                    })),
            );
            return wrap(line);
        }
        if !row.available {
            line = line.child(
                div()
                    .flex_shrink_0()
                    .text_size(px(11.))
                    .text_color(rgb(t.text_muted))
                    .child(if row.version.is_some() {
                        "请在 mise 中检查重复版本"
                    } else if cfg!(windows) && row.tool.winget.is_some() {
                        "需要 WinGet"
                    } else if self.inventory.has_mise() {
                        "注册表中不可用"
                    } else {
                        "需要 mise"
                    }),
            );
            return wrap(line);
        }

        let actions: &[Action] = if row.version.is_some() {
            if row.manager == Manager::Go && row.bin_path.is_some() && !row.package.contains('/') {
                &[Action::Remove]
            } else {
                &[Action::Update, Action::Remove]
            }
        } else {
            &[Action::Install]
        };
        let mut action_bar = div().flex_shrink_0().flex().items_center().gap_1p5();
        for action in actions {
            let op = Operation(row.clone(), action.clone());
            let key = format!(
                "{prefix}-{}-{}-{}",
                row.manager.name(),
                row.package,
                action.label()
            );
            let kind = match action {
                Action::Install => ButtonKind::Primary,
                Action::Update if row.outdated.is_some() => ButtonKind::Primary,
                Action::Update => ButtonKind::Tinted,
                Action::Remove => ButtonKind::DangerTinted,
                _ => ButtonKind::Tinted,
            };
            let key = if row.mise_slots.len() > 1 {
                format!("{key}-{}", row.version.as_deref().unwrap_or_default())
            } else {
                key
            };
            let btn = Button::new(action.label())
                .kind(kind)
                .size(ButtonSize::Small)
                .theme(self.theme);
            action_bar = action_bar.child(
                btn.render()
                    .id(gpui::ElementId::Name(key.clone().into()))
                    .debug_selector(|| key)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pending = Some(op.clone());
                        cx.notify();
                    })),
            );
        }
        wrap(line.child(action_bar))
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn apple_buttons(&self) -> gpui::Div {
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

impl Render for Applications {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.tokens();
        let viewport_width = window.viewport_size().width;
        let compact = viewport_width < px(780.);
        let wide_inspector = viewport_width >= px(960.);

        let query = self.search.read(cx).value().trim().to_lowercase();

        // Populate registry search cache only when query changes.
        if !query.is_empty()
            && matches!(
                self.nav_view,
                NavView::All | NavView::OtherInstalled | NavView::EcosystemTools
            )
            && self.registry_search_cache.0 != query
        {
            let reg_tools = self
                .inventory
                .search_registry(&query, &self.cache.all_tools, 12);
            let reg_rows = self.inventory.rows(&reg_tools);
            self.registry_search_cache = (query.clone(), reg_rows);
        }

        let outdated_ops: Vec<Operation> = self
            .cache
            .rows
            .iter()
            .filter(|r| r.outdated.is_some() && r.available && self.active(r).is_none())
            .map(|r| Operation(r.clone(), Action::Update))
            .collect();

        let topbar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pr_2()
            .when(!compact, |d| {
                d.child(
                    Button::new("")
                        .icon(Icon::Sidebar)
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .id("apps-sidebar-toggle")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_open = !this.sidebar_open;
                            cx.notify();
                        })),
                )
            })
            .child(
                div().flex_1().min_w_0().max_w(px(360.)).child(
                    SearchInput::new("")
                        .pill()
                        .full_width()
                        .control(self.search.clone())
                        .theme(self.theme)
                        .render(),
                ),
            )
            .child(
                Button::new(if self.checking_outdated {
                    "检查中…"
                } else {
                    "检查更新"
                })
                .icon(Icon::Upload)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(self.theme)
                .render()
                .id("apps-check-outdated")
                .on_click(cx.listener(|this, _, _, cx| this.check_outdated(cx))),
            )
            .child(
                Button::new(if self.scanning {
                    "检测中…"
                } else {
                    "刷新"
                })
                .icon(Icon::Refresh)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Small)
                .theme(self.theme)
                .render()
                .id("apps-refresh")
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );

        if self.nav_view == NavView::Store
            && self.auto_store_sync_enabled
            && self.store_catalog.is_empty()
            && !self.store_syncing
        {
            self.auto_store_sync_enabled = false;
            self.sync_store_catalog(cx);
        }

        let main_area = match self.nav_view {
            NavView::Doctor => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_doctor_view(cx)),
            NavView::Sources => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_sources_view(cx)),
            NavView::Workspace => div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .p_4()
                .flex()
                .flex_col()
                .child(self.render_workspace_view(cx)),
            NavView::Store => {
                let mut cat_pills = div().flex().flex_wrap().items_center().gap_1();
                for &cat in StoreCategory::ALL {
                    let selected = self.store_category == cat;
                    cat_pills = cat_pills.child(
                        Button::new(cat.label())
                            .kind(if selected {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Ghost
                            })
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .id(gpui::ElementId::Name(format!("apps-sc-{cat:?}").into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store_category = cat;
                                cx.notify();
                            })),
                    );
                }
                let subtitle = if self.store_catalog.is_empty() {
                    format!(
                        "内置 {} 款精选开源应用 · 同步可浏览全量 Homebrew Cask 与 Formula 目录",
                        self.curated_store.len()
                    )
                } else {
                    format!(
                        "已缓存 {} 款 Cask · {} 个 Formula · {}",
                        self.store_catalog.casks.len(),
                        self.store_catalog.formulae.len(),
                        store::format_timestamp(self.store_catalog.updated_at)
                    )
                };
                let mut header = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child("应用商店"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(t.text_muted))
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        Button::new(if self.store_syncing {
                                            "同步中…"
                                        } else {
                                            "同步目录"
                                        })
                                        .icon(Icon::Refresh)
                                        .kind(ButtonKind::Tinted)
                                        .size(ButtonSize::Small)
                                        .theme(self.theme)
                                        .render()
                                        .id("apps-store-sync")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sync_store_catalog(cx);
                                        })),
                                    )
                                    .child(
                                        Button::new("管理源")
                                            .icon(Icon::Link)
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .id("apps-store-sources")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.nav_view = NavView::Sources;
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(cat_pills);
                if self.store_syncing {
                    header = header.child(
                        IndeterminateProgressBar::new("apps-store-progress").theme(self.theme),
                    );
                }
                if let Some(err) = &self.store_error {
                    header = header.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.danger))
                            .child(err.clone()),
                    );
                }

                self.sync_visible_items(&query);
                let list_area = if self.visible_items.is_empty() {
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .p_6()
                        .text_size(px(12.5))
                        .text_color(rgb(t.text_muted))
                        .child(match self.store_category {
                            StoreCategory::AllCasks | StoreCategory::AllFormulae
                                if self.store_catalog.is_empty() =>
                            {
                                "尚未缓存 Homebrew 全量目录，点击右上角「同步目录」即可拉取（支持代理与离线秒搜）"
                            }
                            StoreCategory::CustomFeeds if self.custom_feeds.is_empty() => {
                                "尚未添加自定义 JSON 订阅源，可前往「软件源管理」添加"
                            }
                            _ => "没有匹配的商店应用",
                        })
                        .into_any_element()
                } else {
                    let list_state = self.list_state.clone();
                    let vlist = gpui::list(
                        list_state.clone(),
                        cx.processor(|this: &mut Self, index: usize, _, cx| {
                            this.render_list_item(index, cx)
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full();
                    div()
                        .id("apps-store-list")
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .pr_2()
                                .flex()
                                .flex_col()
                                .child(vlist),
                        )
                        .child(
                            Scrollbar::vertical_list(&list_state, &self.list_scrollbar)
                                .theme(self.theme)
                                .render()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0(),
                        )
                        .into_any_element()
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(header)
                    .child(list_area)
            }
            _ => {
                let (view_title, view_subtitle) = match self.nav_view {
                    NavView::All => (
                        "全部工具",
                        if cfg!(windows) {
                            "WinGet、mise 与语言生态全局工具"
                        } else {
                            "mise、Homebrew、Cask 与语言生态全局工具"
                        },
                    ),
                    NavView::Installed => ("已安装", "当前本机通过所有已检测源安装的软件"),
                    NavView::Outdated => ("可更新", "检测到有新版本可用的软件包"),
                    NavView::DesktopApps => ("桌面应用", "Homebrew Cask 管理的图形桌面应用"),
                    NavView::EcosystemTools => (
                        "生态工具",
                        "npm / pnpm / Bun / Cargo / uv / pipx / Go 全局工具",
                    ),
                    NavView::OtherInstalled => ("其他已安装", "清单外已检测到的本机 CLI（已按 brew leaves 过滤）"),
                    NavView::Category(cat) => (cat.label(), "按分类浏览受管工具与环境"),
                    _ => ("应用管理", ""),
                };

                let mut header_actions = div().flex_shrink_0().flex().items_center().gap_2();
                if !outdated_ops.is_empty() {
                    let batch = outdated_ops.clone();
                    let n = batch.len();
                    header_actions = header_actions.child(
                        Button::new(format!("全部更新 ({n})"))
                            .icon(Icon::Upload)
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .id("apps-batch-update")
                            .debug_selector(|| "apps-batch-update".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.pending_batch = Some(batch.clone());
                                cx.notify();
                            })),
                    );
                }
                if !compact {
                    header_actions = header_actions.child(
                        Button::new("快照")
                            .icon(Icon::Download)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .id("apps-open-snapshot")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.snapshot_open = true;
                                this.snapshot_import_feedback = None;
                                cx.notify();
                            })),
                    );
                }

                let mut filter_bar = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2();
                let mut source_pills = div().flex().flex_wrap().items_center().gap_1();
                let mut filter_options: Vec<Option<Manager>> = vec![None, Some(Manager::Mise)];
                if cfg!(windows) {
                    filter_options.push(Some(Manager::WinGet));
                } else {
                    filter_options.push(Some(Manager::Brew));
                    filter_options.push(Some(Manager::BrewCask));
                }
                for &m in &self.cache.active_eco_managers {
                    filter_options.push(Some(m));
                }
                for sf in filter_options {
                    let selected = self.source_filter == sf;
                    let label = sf.map(|m| m.short_name()).unwrap_or("全部");
                    source_pills = source_pills.child(
                        Button::new(label)
                            .kind(if selected {
                                ButtonKind::Tinted
                            } else {
                                ButtonKind::Ghost
                            })
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .id(gpui::ElementId::Name(format!("apps-sf-{sf:?}").into()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.source_filter = sf;
                                cx.notify();
                            })),
                    );
                }
                filter_bar = filter_bar.child(source_pills).child(
                    Button::new(format!("排序: {}", self.sort_mode.label()))
                        .icon(Icon::Sort)
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Mini)
                        .theme(self.theme)
                        .render()
                        .id("apps-sort-toggle")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sort_mode = this.sort_mode.next();
                            cx.notify();
                        })),
                );

                let mut header = div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_size(px(18.))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(view_title),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(rgb(t.text_muted))
                                            .child(view_subtitle),
                                    ),
                            )
                            .child(header_actions),
                    )
                    .child(filter_bar);

                if !self.scanning && !self.inventory.has_mise() && !self.inventory.has_winget() {
                    header = header.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(12.))
                            .child(if cfg!(windows) {
                                "请安装或更新应用安装程序以启用 WinGet"
                            } else {
                                "安装 mise 可管理更多工具和插件应用"
                            })
                            .child(
                                Button::new("安装指南")
                                    .kind(ButtonKind::Tinted)
                                    .size(ButtonSize::Small)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(|_, _, cx| {
                                        cx.open_url(if cfg!(windows) {
                                            "https://learn.microsoft.com/zh-cn/windows/package-manager/winget/"
                                        } else {
                                            "https://mise.jdx.dev/getting-started.html"
                                        })
                                    }),
                            ),
                    );
                }
                for warning in &self.inventory.warnings {
                    header = header.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(t.warning))
                            .child(warning.clone()),
                    );
                }

                // Sync virtualized list items (no-op unless cache/view/filter/sort/query changed).
                self.sync_visible_items(&query);

                let list_area = if self.visible_items.is_empty() {
                    div()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .p_6()
                        .text_size(px(12.5))
                        .text_color(rgb(t.text_muted))
                        .child(if self.nav_view == NavView::Outdated {
                            "所有已检测软件均无可用更新（可点击顶部「检查更新」重新联网检测）"
                        } else {
                            "没有匹配的应用"
                        })
                        .into_any_element()
                } else {
                    let list_state = self.list_state.clone();
                    let vlist = gpui::list(
                        list_state.clone(),
                        cx.processor(|this: &mut Self, index: usize, _, cx| {
                            this.render_list_item(index, cx)
                        }),
                    )
                    .flex_1()
                    .min_h_0()
                    .w_full();
                    div()
                        .id("apps-list")
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().w_full().pr_2().flex().flex_col().child(vlist))
                        .child(
                            Scrollbar::vertical_list(&list_state, &self.list_scrollbar)
                                .theme(self.theme)
                                .render()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right_0(),
                        )
                        .into_any_element()
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(header)
                    .child(list_area)
            }
        };

        // Detail inspector (side-by-side on wide windows, dialog on narrow windows)
        let inspected_data = self.inspected_tool.as_deref().and_then(|tid| {
            let tool = self.cache.all_tools.iter().find(|t| t.id == tid)?.clone();
            let tool_rows: Vec<Row> = self
                .cache
                .rows
                .iter()
                .filter(|r| r.tool.id == tid)
                .cloned()
                .collect();
            Some((tool, tool_rows))
        });

        let mut body_row = div()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(main_area);
        if wide_inspector
            && let Some((ref tool, ref tool_rows)) = inspected_data
        {
            body_row = body_row.child(self.render_detail_inspector(tool, tool_rows, false, cx));
        }

        let mut content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .text_color(rgb(t.text))
            .bg(rgb(t.surface))
            .child(body_row);

        if !self.jobs.is_empty() {
            content = content.child(self.render_jobs_drawer(cx));
        }

        if let Some(dialog) = self.render_confirm_dialog(cx) {
            content = content.child(dialog);
        } else if self.snapshot_open {
            content = content.child(self.render_snapshot_dialog(cx));
        } else if !wide_inspector
            && let Some((ref tool, ref tool_rows)) = inspected_data
        {
            let weak = cx.entity().downgrade();
            content = content.child(
                Dialog::new(
                    "apps-detail-dialog",
                    self.render_detail_inspector(tool, tool_rows, true, cx),
                )
                .width(440.)
                .theme(self.theme)
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.inspected_tool = None;
                        cx.notify();
                    });
                })
                .render(),
            );
        }

        let show_sidebar = !compact && self.sidebar_open;
        let sidebar = if show_sidebar {
            self.render_sidebar(&self.cache.counts, cx).into_any_element()
        } else {
            div().into_any_element()
        };

        let outdated_status = if self.cache.counts.outdated > 0 {
            format!("{} 个可更新", self.cache.counts.outdated)
        } else {
            format!(
                "{} 个插件应用",
                self.tools.iter().filter(|t| t.plugin.is_some()).count()
            )
        };

        (self.shell)(WorkspaceSlots {
            topbar: topbar.into_any_element(),
            sidebar,
            content: content.into_any_element(),
            status_bar: Some(WorkspaceStatusBar::text(
                format!(
                    "应用管理  ·  {} / {} 内置已安装  ·  {} 生态工具",
                    self.cache.builtin_installed,
                    self.tools.len(),
                    self.cache.counts.ecosystem_tools
                ),
                outdated_status,
            )),
            sidebar_visible: show_sidebar,
            sidebar_width: if show_sidebar { 212. } else { 0. },
            sidebar_resize_handle: None,
            content_manages_islands: false,
            theme: self.theme,
        })
    }
}
