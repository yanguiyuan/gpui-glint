pub mod agent_tools;
mod connection_dialog;
mod links;
use links::BrowseLocation;
use storage::{Field, FieldLink};
pub mod driver;
pub mod model;
pub mod storage;

use connection_dialog::ConnectionForm;
use driver::{BrowseEdits, CellUpdate, RowFilter};
use gpui::{
    AppContext, ClipboardItem, Context, Entity, Focusable, MouseButton, SharedString, Subscription,
    Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Checkbox, ClosableTab, ClosableTabs, ClosableTabsVariant,
    CodeCard, DataTable, Dialog, Icon, IconButton, PaginationBar, ResizableDivider, ScrollFade,
    SearchInput, SegmentOption, SegmentedControl, Select, SelectEvent, SelectOption, ShellRenderer,
    TableCell, TableColumn, TableEvent, TableRow, TextEntry, Toast, ToastHost, ToastKind,
    WorkspaceSlots,
};
use gpui_glint::theme::ThemePreset;
use model::{ColumnInfo, ConnectionConfig, DbKind, QueryResult, TableInfo, WorkspaceTab};
use std::path::PathBuf;
use uuid::Uuid;

const SIDEBAR_MIN_WIDTH: f32 = 220.;
const SIDEBAR_MAX_WIDTH: f32 = 460.;
const QUERY_EDITOR_MIN_HEIGHT: f32 = 96.;
const QUERY_EDITOR_MAX_HEIGHT: f32 = 420.;

struct CellMenuState {
    row_index: usize,
    column_label: String,
    value: String,
    position: gpui::Point<gpui::Pixels>,
    source: CellMenuSource,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CellMenuSource {
    Browse,
    Structure,
    Query,
}

struct CellDetailModal {
    title: String,
    raw_value: String,
    viewer: Entity<CodeCard>,
}

struct CellEditor {
    config: ConnectionConfig,
    database: Option<String>,
    table: String,
    update: CellUpdate,
    input: Entity<CodeCard>,
    set_null: bool,
    saving: bool,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TableViewMode {
    Data,
    Structure,
}

struct OpenTableState {
    table: String,
    is_view: bool,
    view_mode: TableViewMode,
    browse_page: usize,
    browse_page_size: usize,
    applied_filter: RowFilter,
    row_search_text: String,
    field_select_value: Option<SharedString>,
    structure_search_text: String,
    browse_result: Option<QueryResult>,
    browse_edits: Option<BrowseEdits>,
    browse_table: Option<Entity<DataTable>>,
    structure_columns: Vec<ColumnInfo>,
    structure_table: Option<Entity<DataTable>>,
}

struct OpenSqlState {
    title: String,
    sql_text: String,
    query_search_text: String,
    query_result: Option<QueryResult>,
    query_table: Option<Entity<DataTable>>,
}

enum OpenDbTabKind {
    Table(OpenTableState),
    Sql(OpenSqlState),
}

struct OpenDbTab {
    id: u64,
    kind: OpenDbTabKind,
}

pub struct DbWorkspace {
    shell: Option<ShellRenderer>,
    theme: ThemePreset,
    host_split_pane: bool,
    storage_path: PathBuf,
    connections: Vec<ConnectionConfig>,
    active_connection: Option<Uuid>,
    connection_select: Entity<Select>,
    databases: Vec<String>,
    selected_database: Option<String>,
    database_select: Entity<Select>,
    tables: Vec<TableInfo>,
    selected_table: Option<String>,
    table_filter: Entity<TextEntry>,
    row_search: Entity<TextEntry>,
    field_select: Entity<Select>,
    applied_filter: RowFilter,
    links: Vec<FieldLink>,
    link_start: Option<Field>,
    browse_history: Vec<BrowseLocation>,
    structure_search: Entity<TextEntry>,
    query_search: Entity<TextEntry>,
    tables_scroll: gpui::ScrollHandle,
    tab: WorkspaceTab,
    open_tabs: Vec<OpenDbTab>,
    active_tab_id: Option<u64>,
    next_tab_id: u64,
    next_sql_seq: usize,
    tables_section_open: bool,
    views_section_open: bool,
    connection_menu: Option<gpui::Point<gpui::Pixels>>,
    browse_result: Option<QueryResult>,
    browse_edits: Option<BrowseEdits>,
    browse_table: Option<Entity<DataTable>>,
    browse_page: usize,
    browse_page_size: usize,
    structure_columns: Vec<ColumnInfo>,
    structure_table: Option<Entity<DataTable>>,
    sql_editor: Entity<CodeCard>,
    query_result: Option<QueryResult>,
    query_table: Option<Entity<DataTable>>,
    query_editor_height: f32,
    query_split_resize: Option<(gpui::Pixels, f32)>,
    sidebar_width: f32,
    sidebar_visible: bool,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    loading: bool,
    error: Option<String>,
    dialog: Option<ConnectionForm>,
    pending_delete: Option<Uuid>,
    cell_menu: Option<CellMenuState>,
    cell_detail: Option<CellDetailModal>,
    cell_editor: Option<CellEditor>,
    _save_task: Option<Task<()>>,
    toasts: Entity<ToastHost>,
    _table_subscriptions: Vec<Subscription>,
    _load_task: Option<Task<()>>,
    _query_task: Option<Task<()>>,
    _test_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl DbWorkspace {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::new_with_storage(storage::default_path(), None, cx)
    }

    pub fn hosted(shell: ShellRenderer, cx: &mut Context<Self>) -> Self {
        Self::new_with_storage(storage::default_path(), Some(shell), cx)
    }

    pub fn new_with_storage(
        storage_path: PathBuf,
        shell: Option<ShellRenderer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = storage::load(&storage_path);
        let theme = ThemePreset::Moonstone;
        let connection_select = cx.new(|cx| {
            Select::new(Vec::<SelectOption>::new(), cx)
                .placeholder("选择数据库连接")
                .searchable(true)
                .full_width(true)
                .min_width(80.)
                .width(236.)
                .theme(theme)
        });
        let database_select = cx.new(|cx| {
            Select::new(Vec::<SelectOption>::new(), cx)
                .placeholder("选择数据库")
                .searchable(true)
                .full_width(true)
                .min_width(80.)
                .width(220.)
                .theme(theme)
        });
        let table_filter = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "过滤表或视图…", "");
            e.set_theme(theme, cx);
            e
        });
        let row_search =
            cx.new(|cx| TextEntry::new(cx, "输入关键词，回车搜索全表", "").theme(theme));
        let structure_search =
            cx.new(|cx| TextEntry::new(cx, "搜索字段名、类型或默认值", "").theme(theme));
        let query_search = cx.new(|cx| TextEntry::new(cx, "在 SQL 结果中搜索", "").theme(theme));
        let field_select = cx.new(|cx| {
            Select::new([], cx)
                .placeholder("全部字段")
                .searchable(true)
                .full_width(true)
                .min_width(72.)
                .width(150.)
                .theme(theme)
        });
        let sql_editor = cx.new(|cx| {
            let mut card = CodeCard::new(cx, "sql", "SELECT 1;");
            card.set_theme(theme, cx);
            card
        });
        let toasts = cx.new(|cx| {
            let mut q = ToastHost::new();
            q.set_theme(theme, cx);
            q
        });

        let subscriptions = vec![
            cx.subscribe(&connection_select, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                if let Ok(id) = Uuid::parse_str(value.as_ref())
                    && this.active_connection != Some(id)
                {
                    this.connect_and_load(id, cx);
                }
            }),
            cx.subscribe(&database_select, |this, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(db) = event;
                this.select_database(db.to_string(), cx);
            }),
            cx.observe(&table_filter, |this, _, cx| {
                this.tables_scroll.set_offset(gpui::point(px(0.), px(0.)));
                cx.notify();
            }),
            cx.observe(&row_search, |_, _, cx| cx.notify()),
            cx.subscribe(&field_select, |this, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |s, cx| s.set_selected(Some(value.clone()), cx));
                if !this.applied_filter.keyword.is_empty()
                    && this.row_search.read(cx).value().trim() == this.applied_filter.keyword
                {
                    this.search_rows(false, cx);
                }
                cx.notify();
            }),
            cx.observe(&query_search, |this, input, cx| {
                Self::filter_local(&this.query_table, &input, cx);
            }),
            cx.observe(&structure_search, |this, input, cx| {
                Self::filter_local(&this.structure_table, &input, cx);
            }),
        ];

        let active_connection = saved
            .active_connection
            .filter(|id| saved.connections.iter().any(|c| c.id == *id))
            .or_else(|| saved.connections.first().map(|c| c.id));
        let sidebar_width = saved
            .sidebar_width
            .unwrap_or(260.)
            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);

        let mut workspace = Self {
            shell,
            theme,
            host_split_pane: false,
            storage_path,
            connections: saved.connections,
            active_connection,
            connection_select,
            databases: Vec::new(),
            selected_database: None,
            database_select,
            tables: Vec::new(),
            selected_table: None,
            table_filter,
            row_search,
            field_select,
            applied_filter: RowFilter::default(),
            links: saved.links,
            link_start: None,
            browse_history: Vec::new(),
            structure_search,
            query_search,
            tables_scroll: gpui::ScrollHandle::new(),
            tab: WorkspaceTab::Browse,
            open_tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            next_sql_seq: 1,
            tables_section_open: true,
            views_section_open: true,
            connection_menu: None,
            browse_result: None,
            browse_edits: None,
            browse_table: None,
            browse_page: 1,
            browse_page_size: 50,
            structure_columns: Vec::new(),
            structure_table: None,
            sql_editor,
            query_result: None,
            query_table: None,
            query_editor_height: 170.,
            query_split_resize: None,
            sidebar_width,
            sidebar_visible: true,
            sidebar_resize: None,
            loading: false,
            error: None,
            dialog: None,
            pending_delete: None,
            cell_menu: None,
            cell_detail: None,
            cell_editor: None,
            _save_task: None,
            toasts,
            _table_subscriptions: Vec::new(),
            _load_task: None,
            _query_task: None,
            _test_task: None,
            _subscriptions: subscriptions,
        };

        workspace.sync_connection_select(cx);
        if let Some(id) = workspace.active_connection {
            workspace.connect_and_load(id, cx);
        }
        workspace
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn set_host_split_pane(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.host_split_pane != split {
            self.host_split_pane = split;
            cx.notify();
        }
    }

    pub(crate) fn effective_sidebar_width(&self) -> f32 {
        if self.host_split_pane {
            self.sidebar_width.min(188.)
        } else {
            self.sidebar_width
        }
    }

    pub fn agent_tool_catalog() -> Vec<serde_json::Value> {
        agent_tools::tool_catalog()
    }

    pub fn prepare_agent_tool(
        &self,
        name: &str,
        args: serde_json::Value,
    ) -> Result<agent_tools::PreparedDbTool, String> {
        agent_tools::prepare(
            &self.connections,
            self.active_connection,
            self.selected_database.as_deref(),
            name,
            args,
        )
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        self.connection_select
            .update(cx, |s, cx| s.set_theme(theme, cx));
        self.database_select
            .update(cx, |s, cx| s.set_theme(theme, cx));
        for entry in [&self.row_search, &self.structure_search, &self.query_search] {
            entry.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        self.field_select.update(cx, |s, cx| s.set_theme(theme, cx));
        self.table_filter.update(cx, |e, cx| e.set_theme(theme, cx));
        self.sql_editor.update(cx, |c, cx| c.set_theme(theme, cx));
        self.toasts.update(cx, |t, cx| t.set_theme(theme, cx));
        if let Some(table) = &self.browse_table {
            table.update(cx, |t, cx| t.set_theme(theme, cx));
        }
        if let Some(table) = &self.structure_table {
            table.update(cx, |t, cx| t.set_theme(theme, cx));
        }
        if let Some(table) = &self.query_table {
            table.update(cx, |t, cx| t.set_theme(theme, cx));
        }
        for open in &self.open_tabs {
            match &open.kind {
                OpenDbTabKind::Table(t) => {
                    if let Some(table) = &t.browse_table {
                        table.update(cx, |tbl, cx| tbl.set_theme(theme, cx));
                    }
                    if let Some(table) = &t.structure_table {
                        table.update(cx, |tbl, cx| tbl.set_theme(theme, cx));
                    }
                }
                OpenDbTabKind::Sql(s) => {
                    if let Some(table) = &s.query_table {
                        table.update(cx, |tbl, cx| tbl.set_theme(theme, cx));
                    }
                }
            }
        }
        if let Some(form) = &self.dialog {
            form.set_theme(theme, cx);
        }
        if let Some(editor) = &self.cell_editor {
            editor.input.update(cx, |v, cx| v.set_theme(theme, cx));
        }
        if let Some(detail) = &self.cell_detail {
            detail.viewer.update(cx, |v, cx| v.set_theme(theme, cx));
        }
        cx.notify();
    }

    fn active_config(&self) -> Option<&ConnectionConfig> {
        let id = self.active_connection?;
        self.connections.iter().find(|c| c.id == id)
    }

    fn sync_connection_select(&self, cx: &mut Context<Self>) {
        let options: Vec<SelectOption> = self
            .connections
            .iter()
            .map(|conn| {
                SelectOption::new(
                    conn.id.to_string(),
                    format!("{} ({})", conn.name, conn.kind.short_badge()),
                )
            })
            .collect();
        let selected = self
            .active_connection
            .map(|id| SharedString::from(id.to_string()));
        self.connection_select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected(selected, cx);
        });
    }

    fn persist(&self) {
        let _ = self.save_workspace();
    }

    fn save_workspace(&self) -> Result<(), String> {
        let state = storage::SavedWorkspace {
            links: self.links.clone(),
            connections: self.connections.clone(),
            active_connection: self.active_connection,
            sidebar_width: Some(self.sidebar_width),
        };
        storage::save(&self.storage_path, &state)
    }

    fn push_toast(
        &self,
        message: impl Into<SharedString>,
        kind: ToastKind,
        cx: &mut Context<Self>,
    ) {
        let msg = message.into();
        self.toasts.update(cx, |q, cx| {
            q.push(Toast::new(msg).kind(kind), cx);
        });
    }

    pub fn open_new_connection(&mut self, kind: DbKind, cx: &mut Context<Self>) {
        let n = self.connections.len() + 1;
        let config = ConnectionConfig::new_default(kind, format!("{} 连接 {n}", kind.label()));
        self.dialog = Some(ConnectionForm::from_config(&config, None, self.theme, cx));
        cx.notify();
    }

    pub fn open_edit_connection(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(cfg) = self.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        self.dialog = Some(ConnectionForm::from_config(&cfg, Some(id), self.theme, cx));
        cx.notify();
    }

    fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self._test_task = None;
        cx.notify();
    }

    fn parse_dialog_dsn(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.dialog else {
            return;
        };
        match form.apply_dsn(cx) {
            Ok(msg) => {
                self.push_toast(msg, ToastKind::Success, cx);
            }
            Err(err) => {
                form.parse_hint = None;
                form.error = Some(err);
            }
        }
        cx.notify();
    }

    fn test_dialog_connection(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.dialog else {
            return;
        };
        let config = match form.to_config(cx) {
            Ok(c) => c,
            Err(err) => {
                form.error = Some(err);
                cx.notify();
                return;
            }
        };
        form.error = None;
        form.testing = true;
        form.test_status = None;
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { driver::test_connection(&config) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(form) = &mut this.dialog {
                    form.testing = false;
                    form.test_status = Some(result);
                    cx.notify();
                }
            });
        });
        self._test_task = Some(task);
    }

    fn save_dialog_connection(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &mut self.dialog else {
            return;
        };
        let config = match form.to_config(cx) {
            Ok(c) => c,
            Err(err) => {
                form.error = Some(err);
                cx.notify();
                return;
            }
        };
        let id = config.id;
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == id) {
            *existing = config;
        } else {
            self.connections.push(config);
        }
        self.dialog = None;
        self._test_task = None;
        self.active_connection = Some(id);
        self.sync_connection_select(cx);
        self.persist();
        self.push_toast("连接已保存", ToastKind::Success, cx);
        self.connect_and_load(id, cx);
    }

    pub fn request_delete_connection(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.connections.iter().any(|c| c.id == id) {
            self.pending_delete = Some(id);
            cx.notify();
        }
    }

    pub fn delete_connection(&mut self, id: Uuid, cx: &mut Context<Self>) {
        if self.pending_delete == Some(id) {
            self.pending_delete = None;
        }
        self.links.retain(|link| link.connection != id);
        self.connections.retain(|c| c.id != id);
        if self.active_connection == Some(id) {
            self.invalidate_browse_edits();
            self._load_task = None;
            self.active_connection = self.connections.first().map(|c| c.id);
            self.databases.clear();
            self.selected_database = None;
            self.database_select.update(cx, |select, cx| {
                select.set_options(Vec::<SelectOption>::new(), cx);
                select.set_selected(None, cx);
            });
            self.tables.clear();
            self.selected_table = None;
            self.link_start = None;
            self.browse_history.clear();
            self.open_tabs.clear();
            self.active_tab_id = None;
            self.next_sql_seq = 1;
            self.connection_menu = None;
            self.browse_result = None;
            self.browse_table = None;
            self.structure_columns.clear();
            self.structure_table = None;
            self.query_result = None;
            self.query_table = None;
            self.sync_connection_select(cx);
            if let Some(next) = self.active_connection {
                self.connect_and_load(next, cx);
            }
        } else {
            self.sync_connection_select(cx);
        }
        self.persist();
        cx.notify();
    }

    pub fn connect_and_load(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.invalidate_browse_edits();
        self.active_connection = Some(id);
        self.sync_connection_select(cx);
        self.persist();
        let Some(config) = self.active_config().cloned() else {
            return;
        };
        self.loading = true;
        self.error = None;
        self.databases.clear();
        self.tables.clear();
        self.selected_table = None;
        self.link_start = None;
        self.browse_history.clear();
        self.open_tabs.clear();
        self.active_tab_id = None;
        self.next_sql_seq = 1;
        self.connection_menu = None;
        self.browse_result = None;
        self.browse_table = None;
        self.structure_columns.clear();
        self.structure_table = None;
        self.query_result = None;
        self.query_table = None;
        self.selected_database =
            (!config.database.trim().is_empty()).then(|| config.database.trim().to_owned());
        cx.notify();

        let default_db = self.selected_database.clone();
        let task = cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let dbs = driver::list_databases(&config)?;
                    let chosen_db = default_db
                        .filter(|d| dbs.iter().any(|x| x == d))
                        .or_else(|| dbs.first().cloned());
                    let tables = match chosen_db.as_deref() {
                        Some(db) => driver::list_tables(&config, Some(db))?,
                        None if config.kind.is_file_based() => driver::list_tables(&config, None)?,
                        None => Vec::new(),
                    };
                    Ok::<_, String>((dbs, chosen_db, tables))
                })
                .await;

            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match outcome {
                    Ok((dbs, chosen_db, tables)) => {
                        this.databases = dbs.clone();
                        this.selected_database = chosen_db.clone();
                        this.database_select.update(cx, |sel, cx| {
                            let opts: Vec<SelectOption> = dbs
                                .into_iter()
                                .map(|d| SelectOption::new(d.clone(), d))
                                .collect();
                            sel.set_options(opts, cx);
                            sel.set_selected(chosen_db.clone().map(SharedString::from), cx);
                        });
                        this.tables = tables;
                        if let Some(first) = this.tables.first().map(|t| t.name.clone()) {
                            this.select_table(first, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.push_toast(err, ToastKind::Error, cx);
                        cx.notify();
                    }
                }
            });
        });
        self._load_task = Some(task);
    }

    pub fn select_database(&mut self, database: String, cx: &mut Context<Self>) {
        if self.selected_database.as_deref() == Some(database.as_str()) {
            return;
        }
        self.invalidate_browse_edits();
        self.selected_database = Some(database.clone());
        self.database_select.update(cx, |s, cx| {
            s.set_selected(Some(SharedString::from(database.clone())), cx);
        });
        let Some(config) = self.active_config().cloned() else {
            return;
        };
        self.loading = true;
        self.error = None;
        self.tables.clear();
        self.selected_table = None;
        self.link_start = None;
        self.browse_history.clear();
        self.open_tabs.clear();
        self.active_tab_id = None;
        self.next_sql_seq = 1;
        self.connection_menu = None;
        self.browse_result = None;
        self.browse_table = None;
        self.structure_columns.clear();
        self.structure_table = None;
        self.query_result = None;
        self.query_table = None;
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { driver::list_tables(&config, Some(&database)) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match outcome {
                    Ok(tables) => {
                        this.tables = tables;
                        if let Some(first) = this.tables.first().map(|t| t.name.clone()) {
                            this.select_table(first, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.push_toast(err, ToastKind::Error, cx);
                        cx.notify();
                    }
                }
            });
        });
        self._load_task = Some(task);
    }

    fn filter_local(
        table: &Option<Entity<DataTable>>,
        input: &Entity<TextEntry>,
        cx: &mut Context<Self>,
    ) {
        if let Some(table) = table {
            let query = input.read(cx).value().to_owned();
            table.update(cx, |t, cx| t.set_search_query(query, cx));
        }
        cx.notify();
    }

    fn clear_row_search(&mut self, cx: &mut Context<Self>) {
        self.row_search.update(cx, |e, cx| e.set_value("", cx));
        self.field_select
            .update(cx, |s, cx| s.set_selected(None, cx));
        self.applied_filter = RowFilter::default();
    }

    fn draft_filter(&self, cx: &Context<Self>) -> RowFilter {
        let input = self.row_search.read(cx).value();
        if self.applied_filter.exact
            && input == self.applied_filter.keyword
            && self
                .field_select
                .read(cx)
                .value()
                .and_then(|v| v.strip_prefix("field:"))
                == self.applied_filter.column.as_deref()
        {
            return self.applied_filter.clone();
        }
        let keyword = input.trim().to_owned();
        if keyword.is_empty() {
            return RowFilter::default();
        }
        let column = self
            .field_select
            .read(cx)
            .value()
            .and_then(|v| v.strip_prefix("field:"))
            .map(str::to_owned);
        RowFilter {
            exact: false,
            keyword,
            column,
        }
    }

    fn search_rows(&mut self, clear: bool, cx: &mut Context<Self>) {
        if clear {
            self.clear_row_search(cx);
        } else {
            self.applied_filter = self.draft_filter(cx);
        }
        self.browse_page = 1;
        self.reload_active_table(cx);
    }

    fn reset_active_table_fields(&mut self, cx: &mut Context<Self>) {
        self.clear_row_search(cx);
        self.structure_search
            .update(cx, |e, cx| e.set_value("", cx));
        self.field_select.update(cx, |s, cx| s.set_options([], cx));
        self.browse_result = None;
        self.browse_edits = None;
        self.browse_table = None;
        self.structure_columns.clear();
        self.structure_table = None;
        self.browse_page = 1;
    }

    fn park_active_tab(&mut self, cx: &Context<Self>) {
        let Some(active_id) = self.active_tab_id else {
            return;
        };
        let Some(tab) = self.open_tabs.iter_mut().find(|t| t.id == active_id) else {
            return;
        };
        match &mut tab.kind {
            OpenDbTabKind::Table(state) => {
                state.view_mode = if self.tab == WorkspaceTab::Structure {
                    TableViewMode::Structure
                } else {
                    TableViewMode::Data
                };
                state.browse_page = self.browse_page;
                state.browse_page_size = self.browse_page_size;
                state.applied_filter = self.applied_filter.clone();
                state.row_search_text = self.row_search.read(cx).value().to_owned();
                state.field_select_value = self.field_select.read(cx).value().cloned();
                state.structure_search_text = self.structure_search.read(cx).value().to_owned();
                state.browse_result = self.browse_result.take();
                state.browse_edits = self.browse_edits.take();
                state.browse_table = self.browse_table.take();
                state.structure_columns = std::mem::take(&mut self.structure_columns);
                state.structure_table = self.structure_table.take();
            }
            OpenDbTabKind::Sql(state) => {
                state.sql_text = self.sql_editor.read(cx).content().to_owned();
                state.query_search_text = self.query_search.read(cx).value().to_owned();
                state.query_result = self.query_result.take();
                state.query_table = self.query_table.take();
            }
        }
    }

    fn restore_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(idx) = self.open_tabs.iter().position(|t| t.id == id) else {
            return;
        };
        self.active_tab_id = Some(id);
        self.cell_menu = None;
        self.close_cell_editor();
        match &mut self.open_tabs[idx].kind {
            OpenDbTabKind::Table(state) => {
                let table_name = state.table.clone();
                let view_mode = state.view_mode;
                let browse_page = state.browse_page;
                let browse_page_size = state.browse_page_size;
                let applied_filter = state.applied_filter.clone();
                let row_search_text = state.row_search_text.clone();
                let field_select_value = state.field_select_value.clone();
                let structure_search_text = state.structure_search_text.clone();
                let browse_result = state.browse_result.take();
                let browse_edits = state.browse_edits.take();
                let browse_table = state.browse_table.take();
                let structure_columns = std::mem::take(&mut state.structure_columns);
                let structure_table = state.structure_table.take();

                self.selected_table = Some(table_name);
                self.tab = match view_mode {
                    TableViewMode::Data => WorkspaceTab::Browse,
                    TableViewMode::Structure => WorkspaceTab::Structure,
                };
                self.browse_page = browse_page;
                self.browse_page_size = browse_page_size;
                self.applied_filter = applied_filter;
                self.browse_result = browse_result;
                self.browse_edits = browse_edits;
                self.browse_table = browse_table;
                self.structure_columns = structure_columns;
                self.structure_table = structure_table;

                self.row_search
                    .update(cx, |e, cx| e.set_value(row_search_text, cx));
                self.structure_search
                    .update(cx, |e, cx| e.set_value(structure_search_text, cx));
                let field_opts: Vec<SelectOption> = std::iter::once(SelectOption::new("all", "全部字段"))
                    .chain(
                        self.structure_columns
                            .iter()
                            .map(|c| SelectOption::new(format!("field:{}", c.name), c.name.clone())),
                    )
                    .collect();
                self.field_select.update(cx, |select, cx| {
                    select.set_options(field_opts, cx);
                    select.set_selected(field_select_value, cx);
                });
                if self.browse_result.is_none() {
                    self.reload_active_table(cx);
                }
            }
            OpenDbTabKind::Sql(state) => {
                let sql_text = state.sql_text.clone();
                let query_search_text = state.query_search_text.clone();
                let query_result = state.query_result.take();
                let query_table = state.query_table.take();

                self.tab = WorkspaceTab::Query;
                self.query_result = query_result;
                self.query_table = query_table;
                self.sql_editor
                    .update(cx, |ed, cx| ed.set_content(sql_text, cx));
                self.query_search
                    .update(cx, |e, cx| e.set_value(query_search_text, cx));
            }
        }
    }

    pub fn switch_to_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.active_tab_id == Some(id) {
            return;
        }
        self.park_active_tab(cx);
        self.restore_tab(id, cx);
        cx.notify();
    }

    pub fn open_new_sql_tab(&mut self, cx: &mut Context<Self>) {
        self.park_active_tab(cx);
        let default_sql = if let Some(table) = &self.selected_table {
            let quoted = match self.active_config().map(|c| c.kind) {
                Some(DbKind::MySql) => format!("`{table}`"),
                _ => format!("\"{table}\""),
            };
            format!("SELECT * FROM {quoted} LIMIT 100;")
        } else {
            "SELECT 1;".to_owned()
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let title = format!("SQL {}", self.next_sql_seq);
        self.next_sql_seq += 1;
        self.open_tabs.push(OpenDbTab {
            id,
            kind: OpenDbTabKind::Sql(OpenSqlState {
                title,
                sql_text: default_sql,
                query_search_text: String::new(),
                query_result: None,
                query_table: None,
            }),
        });
        self.restore_tab(id, cx);
        cx.notify();
    }

    pub fn close_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(idx) = self.open_tabs.iter().position(|t| t.id == id) else {
            return;
        };
        let was_active = self.active_tab_id == Some(id);
        self.open_tabs.remove(idx);
        if was_active {
            self.active_tab_id = None;
            self.cell_menu = None;
            self.close_cell_editor();
            if let Some(next_id) = self
                .open_tabs
                .get(idx.min(self.open_tabs.len().saturating_sub(1)))
                .map(|t| t.id)
            {
                self.restore_tab(next_id, cx);
            } else {
                self.selected_table = None;
                self.reset_active_table_fields(cx);
                self.query_result = None;
                self.query_table = None;
                self.tab = WorkspaceTab::Browse;
            }
        }
        cx.notify();
    }

    fn ensure_table_tab_active(&mut self, table: String, cx: &mut Context<Self>) {
        if let Some(existing_id) = self.open_tabs.iter().find_map(|t| match &t.kind {
            OpenDbTabKind::Table(state) if state.table == table => Some(t.id),
            _ => None,
        }) {
            if self.active_tab_id != Some(existing_id) {
                self.park_active_tab(cx);
                self.restore_tab(existing_id, cx);
            }
            return;
        }
        self.park_active_tab(cx);
        let is_view = self
            .tables
            .iter()
            .any(|info| info.name == table && info.is_view);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.open_tabs.push(OpenDbTab {
            id,
            kind: OpenDbTabKind::Table(OpenTableState {
                table: table.clone(),
                is_view,
                view_mode: TableViewMode::Data,
                browse_page: 1,
                browse_page_size: self.browse_page_size,
                applied_filter: RowFilter::default(),
                row_search_text: String::new(),
                field_select_value: None,
                structure_search_text: String::new(),
                browse_result: None,
                browse_edits: None,
                browse_table: None,
                structure_columns: Vec::new(),
                structure_table: None,
            }),
        });
        self.active_tab_id = Some(id);
        self.selected_table = Some(table);
        self.reset_active_table_fields(cx);
        self.tab = WorkspaceTab::Browse;
    }

    pub fn select_table(&mut self, table: String, cx: &mut Context<Self>) {
        self.browse_history.clear();
        if let Some(existing_id) = self.open_tabs.iter().find_map(|t| match &t.kind {
            OpenDbTabKind::Table(state) if state.table == table => Some(t.id),
            _ => None,
        }) {
            if self.active_tab_id != Some(existing_id) {
                self.park_active_tab(cx);
                self.restore_tab(existing_id, cx);
            }
            if self.applied_filter.exact {
                self.clear_row_search(cx);
                self.browse_page = 1;
                self.reload_active_table(cx);
            } else if self.browse_result.is_none() {
                self.reload_active_table(cx);
            }
            cx.notify();
            return;
        }
        self.ensure_table_tab_active(table, cx);
        self.reload_active_table(cx);
    }

    pub fn reload_active_table(&mut self, cx: &mut Context<Self>) {
        self.invalidate_browse_edits();
        let (Some(config), Some(table)) =
            (self.active_config().cloned(), self.selected_table.clone())
        else {
            return;
        };
        let db = self.selected_database.clone();
        let filter = self.applied_filter.clone();
        self.browse_table = None;
        self.browse_result = None;
        let page = self.browse_page;
        let page_size = self.browse_page_size;
        let is_table = self
            .tables
            .iter()
            .any(|info| info.name == table && !info.is_view);
        let link_fields = is_table.then(|| self.link_fields(&table));
        self.loading = true;
        self.error = None;
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let cols = driver::describe_table(&config, db.as_deref(), &table)?;

                    let (rows, edits) = driver::fetch_browse_rows(
                        &config,
                        db.as_deref(),
                        &table,
                        (page, page_size),
                        link_fields.as_deref(),
                        &cols,
                        &filter,
                    )?;
                    Ok::<_, String>((rows, cols, edits))
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match outcome {
                    Ok((rows, cols, edits)) => {
                        this.cell_menu = None;
                        this.browse_edits = edits;
                        let browse_table = Self::build_result_table(&rows, this.theme, cx);
                        if (this.applied_filter.exact || !this.applied_filter.keyword.is_empty())
                            && rows.rows.is_empty()
                        {
                            browse_table.update(cx, |table, cx| {
                                table.set_empty_row(
                                    Some("没有匹配的记录，试试其他关键词或重置筛选".into()),
                                    cx,
                                )
                            });
                        }
                        let structure_table = Self::build_structure_table(&cols, this.theme, cx);
                        this.subscribe_table(&browse_table, CellMenuSource::Browse, cx);
                        this.subscribe_table(&structure_table, CellMenuSource::Structure, cx);
                        this.browse_table = Some(browse_table);
                        this.browse_result = Some(rows);
                        this.structure_table = Some(structure_table);
                        Self::filter_local(&this.structure_table, &this.structure_search, cx);
                        this.field_select.update(cx, |select, cx| {
                            select.set_options(
                                std::iter::once(SelectOption::new("all", "全部字段")).chain(
                                    cols.iter().map(|c| {
                                        SelectOption::new(
                                            format!("field:{}", c.name),
                                            c.name.clone(),
                                        )
                                    }),
                                ),
                                cx,
                            );
                        });
                        this.structure_columns = cols;
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.push_toast(err, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        });
        self._load_task = Some(task);
    }

    pub fn run_sql_query(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.active_config().cloned() else {
            self.push_toast("请先创建并选择一个数据库连接", ToastKind::Warning, cx);
            return;
        };
        let db = self.selected_database.clone();
        self.query_search.update(cx, |e, cx| e.set_value("", cx));
        self.query_table = None;
        self.query_result = None;
        let sql = self.sql_editor.read(cx).content().to_owned();
        self.loading = true;
        self.error = None;
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { driver::execute_query(&config, db.as_deref(), &sql) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.loading = false;
                match outcome {
                    Ok(res) => {
                        if let Some(msg) = &res.message {
                            this.push_toast(msg.clone(), ToastKind::Success, cx);
                        }
                        this.query_table = if res.columns.is_empty() {
                            None
                        } else {
                            let table = Self::build_result_table(&res, this.theme, cx);
                            this.subscribe_table(&table, CellMenuSource::Query, cx);
                            Some(table)
                        };
                        this.query_result = Some(res);
                        Self::filter_local(&this.query_table, &this.query_search, cx);
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.push_toast(err, ToastKind::Error, cx);
                    }
                }
                cx.notify();
            });
        });
        self._query_task = Some(task);
    }

    fn subscribe_table(
        &mut self,
        table: &Entity<DataTable>,
        source: CellMenuSource,
        cx: &mut Context<Self>,
    ) {
        let sub = cx.subscribe(table, move |this, entity, event: &TableEvent, cx| {
            let current = match source {
                CellMenuSource::Browse => &this.browse_table,
                CellMenuSource::Structure => &this.structure_table,
                CellMenuSource::Query => &this.query_table,
            };
            if current.as_ref() != Some(&entity) {
                return;
            }
            if let TableEvent::CellContextMenu {
                row_index,
                column_label,
                value,
                position,
                ..
            } = event
            {
                this.cell_menu = Some(CellMenuState {
                    row_index: *row_index,
                    column_label: column_label.to_string(),
                    value: value.to_string(),
                    position: *position,
                    source,
                });
                cx.notify();
            }
        });
        self._table_subscriptions.push(sub);
        if self._table_subscriptions.len() > 64 {
            let drain = self._table_subscriptions.len() - 64;
            self._table_subscriptions.drain(..drain);
        }
    }

    fn invalidate_browse_edits(&mut self) {
        self.browse_edits = None;
        self.cell_menu = None;
        self.close_cell_editor();
    }

    fn close_cell_editor(&mut self) {
        if self
            .cell_editor
            .as_ref()
            .is_some_and(|editor| !editor.saving)
        {
            self.cell_editor = None;
        }
    }

    fn editable_cell(&self, menu: &CellMenuState) -> Option<CellUpdate> {
        if menu.source != CellMenuSource::Browse || self.tab != WorkspaceTab::Browse {
            return None;
        }
        self.browse_edits
            .as_ref()?
            .cell(menu.row_index, &menu.column_label)
    }

    fn open_cell_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = self
            .cell_menu
            .as_ref()
            .and_then(|menu| self.editable_cell(menu))
        else {
            return;
        };
        let (Some(config), Some(table)) =
            (self.active_config().cloned(), self.selected_table.clone())
        else {
            return;
        };
        let original = update.original_value(config.kind);
        let set_null = original.is_none();
        let input = cx.new(|cx| {
            let mut editor = CodeCard::new(cx, "text", original.unwrap_or_default());
            editor.set_theme(self.theme, cx);
            editor.set_show_header(false, cx);
            editor.set_read_only(set_null, cx);
            editor
        });
        self.cell_editor = Some(CellEditor {
            config,
            database: self.selected_database.clone(),
            table,
            update,
            input: input.clone(),
            set_null,
            saving: false,
            error: None,
        });
        self.cell_menu = None;
        window.focus(&input.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn save_cell(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.cell_editor.as_mut().filter(|editor| !editor.saving) else {
            return;
        };
        let value = (!editor.set_null).then(|| editor.input.read(cx).content().to_owned());
        if value.as_deref() == editor.update.original_value(editor.config.kind) {
            self.close_cell_editor();
            cx.notify();
            return;
        }
        editor.saving = true;
        editor.error = None;
        editor
            .input
            .update(cx, |input, cx| input.set_read_only(true, cx));
        let config = editor.config.clone();
        let database = editor.database.clone();
        let table = editor.table.clone();
        let update = editor.update.clone();
        self._save_task = Some(cx.spawn(async move |weak, cx| {
            let target = (config.clone(), database.clone(), table.clone());
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    update.save(&config, database.as_deref(), &table, value.as_deref())
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                match outcome {
                    Ok(()) => {
                        this.cell_editor = None;
                        this.push_toast("单元格已保存", ToastKind::Success, cx);
                        let (config, database, table) = target;
                        if this.active_config() == Some(&config)
                            && this.selected_database == database
                            && this.selected_table.as_deref() == Some(&table)
                        {
                            this.reload_active_table(cx);
                        }
                    }
                    Err(error) => {
                        if let Some(editor) = &mut this.cell_editor {
                            editor.saving = false;
                            editor.error = Some(error);
                            editor
                                .input
                                .update(cx, |input, cx| input.set_read_only(editor.set_null, cx));
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn render_cell_editor(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let editor = self.cell_editor.as_ref()?;
        let palette = self.theme.palette();
        let mut null_checkbox = Checkbox::new("设为 NULL")
            .checked(editor.set_null)
            .theme(self.theme);
        if !editor.saving {
            let weak = cx.entity().downgrade();
            null_checkbox = null_checkbox.on_change(move |checked, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(editor) = this.cell_editor.as_mut().filter(|editor| !editor.saving)
                    {
                        editor.set_null = checked;
                        editor
                            .input
                            .update(cx, |input, cx| input.set_read_only(checked, cx));
                        cx.notify();
                    }
                });
            });
        }

        let mut cancel = Button::new("取消").theme(self.theme);
        let mut save = Button::new(if editor.saving {
            "保存中…"
        } else {
            "保存"
        })
        .kind(ButtonKind::Primary)
        .theme(self.theme);
        if editor.saving {
            cancel = cancel.disabled();
            save = save.disabled();
        }

        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("编辑单元格"),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .font_family("Menlo")
                    .text_color(rgb(palette.text_muted))
                    .child(format!("{} · {}", editor.table, editor.update.column.name)),
            )
            .child(
                div()
                    .h(px(116.))
                    .overflow_hidden()
                    .rounded(px(6.))
                    .when(editor.set_null, |d| d.opacity(0.5))
                    .child(editor.input.clone()),
            )
            .when(editor.update.column.nullable, |d| {
                d.child(null_checkbox.render())
            })
            .when_some(editor.error.clone(), |d, error| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xc24141))
                        .child(error),
                )
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(cancel.render().on_click(cx.listener(|this, _, _, cx| {
                        this.close_cell_editor();
                        cx.notify();
                    })))
                    .child(
                        div()
                            .id("db-save-cell")
                            .debug_selector(|| "db-save-cell".into())
                            .child(
                                save.render()
                                    .on_click(cx.listener(|this, _, _, cx| this.save_cell(cx))),
                            ),
                    ),
            );

        let weak = cx.entity().downgrade();
        Some(
            Dialog::new("db-edit-cell-dialog", content)
                .theme(self.theme)
                .width(520.)
                .dismissible(!editor.saving)
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.close_cell_editor();
                        cx.notify();
                    });
                })
                .render(),
        )
    }

    fn copy_cell_value(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.cell_menu = None;
        self.push_toast("已复制单元格值", ToastKind::Success, cx);
        cx.notify();
    }

    fn copy_row_json(&mut self, source: CellMenuSource, row_index: usize, cx: &mut Context<Self>) {
        let json_text = match source {
            CellMenuSource::Browse => self.browse_result.as_ref().and_then(|res| {
                res.rows.get(row_index).map(|row| {
                    let mut map = serde_json::Map::new();
                    for (col, val) in res.columns.iter().zip(row.iter()) {
                        map.insert(col.clone(), serde_json::Value::String(val.clone()));
                    }
                    serde_json::to_string_pretty(&map).unwrap_or_default()
                })
            }),
            CellMenuSource::Query => self.query_result.as_ref().and_then(|res| {
                res.rows.get(row_index).map(|row| {
                    let mut map = serde_json::Map::new();
                    for (col, val) in res.columns.iter().zip(row.iter()) {
                        map.insert(col.clone(), serde_json::Value::String(val.clone()));
                    }
                    serde_json::to_string_pretty(&map).unwrap_or_default()
                })
            }),
            CellMenuSource::Structure => self.structure_columns.get(row_index).map(|col| {
                serde_json::to_string_pretty(&serde_json::json!({
                    "name": col.name,
                    "data_type": col.data_type,
                    "nullable": col.nullable,
                    "primary_key": col.primary_key,
                    "default_value": col.default_value,
                }))
                .unwrap_or_default()
            }),
        };
        if let Some(text) = json_text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.push_toast("已复制整行 JSON", ToastKind::Success, cx);
        }
        self.cell_menu = None;
        cx.notify();
    }

    fn open_cell_detail(&mut self, title: String, value: String, cx: &mut Context<Self>) {
        let trimmed = value.trim();
        let (lang, display) = if (trimmed.starts_with('{') && trimmed.ends_with('}'))
            || (trimmed.starts_with('[') && trimmed.ends_with(']'))
        {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
                (
                    "json",
                    serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| value.clone()),
                )
            } else {
                ("text", value.clone())
            }
        } else {
            ("text", value.clone())
        };
        let theme = self.theme;
        let viewer = cx.new(|cx| {
            let mut card = CodeCard::new(cx, lang, display).read_only(true).viewport();
            card.set_theme(theme, cx);
            card
        });
        self.cell_detail = Some(CellDetailModal {
            title,
            raw_value: value,
            viewer,
        });
        self.cell_menu = None;
        cx.notify();
    }

    fn display_text_width(text: &str, char_px: f32) -> f32 {
        let first_line = text.lines().next().unwrap_or("");
        let mut width = 0.0f32;
        for ch in first_line.chars().take(64) {
            width += if ch.is_ascii() {
                char_px
            } else {
                char_px * 1.65
            };
        }
        width
    }

    fn compute_column_layout(result: &QueryResult) -> Vec<(f32, bool)> {
        let mut widths: Vec<f32> = result
            .columns
            .iter()
            .enumerate()
            .map(|(col_idx, name)| {
                let header_w = Self::display_text_width(name, 8.2) + 46.;
                let content_w = result
                    .rows
                    .iter()
                    .take(50)
                    .filter_map(|row| row.get(col_idx))
                    .map(|cell| Self::display_text_width(cell, 7.6) + 22.)
                    .fold(0.0f32, f32::max);
                header_w.max(content_w).clamp(110., 460.)
            })
            .collect();

        let total_w: f32 = widths.iter().sum();
        let mut flexible = vec![false; widths.len()];
        if total_w < 880. && !widths.is_empty() {
            let mut any_flex = false;
            for (idx, w) in widths.iter().enumerate() {
                if *w >= 180. {
                    flexible[idx] = true;
                    any_flex = true;
                }
            }
            if !any_flex
                && let Some((max_idx, _)) =
                    widths.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))
            {
                flexible[max_idx] = true;
            }
            let _ = &mut widths;
        }

        widths.into_iter().zip(flexible).collect()
    }

    fn format_csv_cell(cell: &str) -> String {
        if cell.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", cell.replace('"', "\"\""))
        } else {
            cell.to_owned()
        }
    }

    pub(crate) fn format_result_csv(result: &QueryResult) -> String {
        let mut out = String::new();
        out.push_str(
            &result
                .columns
                .iter()
                .map(|c| Self::format_csv_cell(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        for row in &result.rows {
            out.push('\n');
            out.push_str(
                &row.iter()
                    .map(|c| Self::format_csv_cell(c))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        out
    }

    fn copy_result_csv(&mut self, source: CellMenuSource, cx: &mut Context<Self>) {
        let result = match source {
            CellMenuSource::Browse => self.browse_result.as_ref(),
            CellMenuSource::Query => self.query_result.as_ref(),
            CellMenuSource::Structure => None,
        };
        if let Some(res) = result {
            let csv = Self::format_result_csv(res);
            cx.write_to_clipboard(ClipboardItem::new_string(csv));
            self.push_toast(
                format!("已复制 {} 行 CSV 到剪贴板", res.rows.len()),
                ToastKind::Success,
                cx,
            );
            cx.notify();
        }
    }

    fn build_result_table(
        result: &QueryResult,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Entity<DataTable> {
        let layout = Self::compute_column_layout(result);
        let columns: Vec<TableColumn> = result
            .columns
            .iter()
            .zip(layout)
            .map(|(name, (width, is_flexible))| {
                let mut col = TableColumn::new(name.clone(), width).sortable();
                if is_flexible {
                    col = col.flexible();
                }
                col
            })
            .collect();
        let rows: Vec<TableRow> = result
            .rows
            .iter()
            .enumerate()
            .map(|(row_idx, cells)| {
                TableRow::new(
                    format!("row-{row_idx}"),
                    cells.iter().map(|v| {
                        if v == "NULL" {
                            TableCell::null_badge("NULL")
                        } else {
                            TableCell::mono(v.clone())
                        }
                    }),
                )
            })
            .collect();
        let page_size = rows.len().max(100);
        cx.new(|cx| {
            DataTable::new(cx, columns, rows)
                .compact()
                .document()
                .embedded()
                .empty_row("暂无记录")
                .fill_height()
                .page_size(page_size)
                .theme(theme)
        })
    }

    fn build_structure_table(
        columns: &[ColumnInfo],
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Entity<DataTable> {
        let table_cols = vec![
            TableColumn::new("字段名", 180.).sortable(),
            TableColumn::new("类型", 160.),
            TableColumn::new("允许空", 90.),
            TableColumn::new("主键", 80.),
            TableColumn::new("默认值", 180.).flexible(),
        ];
        let rows: Vec<TableRow> = columns
            .iter()
            .enumerate()
            .map(|(idx, col)| {
                TableRow::new(
                    format!("col-{idx}"),
                    [
                        TableCell::mono(col.name.clone()),
                        TableCell::mono(col.data_type.clone()),
                        TableCell::text(if col.nullable { "是" } else { "否" }),
                        TableCell::text(if col.primary_key { "PK" } else { "-" }),
                        TableCell::mono(if col.default_value.is_empty() {
                            "-".to_owned()
                        } else {
                            col.default_value.clone()
                        }),
                    ],
                )
            })
            .collect();
        let page_size = rows.len().max(100);
        cx.new(|cx| {
            DataTable::new(cx, table_cols, rows)
                .compact()
                .document()
                .embedded()
                .fill_height()
                .page_size(page_size)
                .theme(theme)
        })
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let tokens = self.theme.tokens();
        let islands = self.theme.uses_floating_islands();
        let active_id = self.active_connection;
        let filter = self.table_filter.read(cx).value().trim().to_lowercase();
        let filtered_tables: Vec<&TableInfo> = self
            .tables
            .iter()
            .filter(|t| filter.is_empty() || t.name.to_lowercase().contains(&filter))
            .collect();
        let regular_tables: Vec<&TableInfo> = filtered_tables
            .iter()
            .copied()
            .filter(|t| !t.is_view)
            .collect();
        let views: Vec<&TableInfo> = filtered_tables
            .iter()
            .copied()
            .filter(|t| t.is_view)
            .collect();

        let mut table_list = div()
            .id("db-tables-scroll")
            .track_scroll(&self.tables_scroll)
            .size_full()
            .overflow_y_scroll()
            .px_2()
            .pb_3()
            .flex()
            .flex_col()
            .gap_0p5();

        if self.active_connection.is_none() {
            table_list = table_list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child("暂无连接，请在右上角新建数据库连接"),
            );
        } else if filtered_tables.is_empty() && !self.loading {
            table_list = table_list.child(
                div()
                    .px_2()
                    .py_3()
                    .text_size(px(11.5))
                    .text_color(rgb(p.text_muted))
                    .child(if self.tables.is_empty() {
                        "当前库暂无表或视图"
                    } else {
                        "没有匹配的表或视图"
                    }),
            );
        } else {
            let render_item = |table: &TableInfo, cx: &mut Context<Self>| {
                let selected = self.tab != WorkspaceTab::Query
                    && self.selected_table.as_deref() == Some(table.name.as_str());
                let is_open = self.open_tabs.iter().any(|t| match &t.kind {
                    OpenDbTabKind::Table(state) => state.table == table.name,
                    OpenDbTabKind::Sql(_) => false,
                });
                let name = table.name.clone();
                let icon = if table.is_view {
                    Icon::Eye
                } else {
                    Icon::Table
                };
                div()
                    .id(SharedString::from(format!("db-table-{}", table.name)))
                    .px_2()
                    .py_1()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .cursor_pointer()
                    .when(selected, |d| {
                        d.bg(rgb(p.accent_tint))
                            .text_color(rgb(p.accent))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!selected, |d| {
                        d.text_color(rgb(p.text))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                    })
                    .child(
                        icon.render(13.)
                            .text_color(rgb(if selected { p.accent } else { p.text_muted }))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .child(table.name.clone()),
                    )
                    .when(is_open && !selected, |d| {
                        d.child(
                            div()
                                .size(px(5.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(p.accent)),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_table(name.clone(), cx);
                    }))
            };

            if !regular_tables.is_empty() {
                table_list = table_list.child(
                    div()
                        .id("db-section-tables")
                        .px_1p5()
                        .py_1()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                        .child(
                            if self.tables_section_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .render(11.),
                        )
                        .child(format!("数据表 ({})", regular_tables.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tables_section_open = !this.tables_section_open;
                            cx.notify();
                        })),
                );
                if self.tables_section_open {
                    for table in &regular_tables {
                        table_list = table_list.child(render_item(table, cx));
                    }
                }
            }

            if !views.is_empty() {
                table_list = table_list.child(
                    div()
                        .id("db-section-views")
                        .mt_1()
                        .px_1p5()
                        .py_1()
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .gap_1()
                        .cursor_pointer()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.text_color(rgb(p.text)))
                        .child(
                            if self.views_section_open {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .render(11.),
                        )
                        .child(format!("视图 ({})", views.len()))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.views_section_open = !this.views_section_open;
                            cx.notify();
                        })),
                );
                if self.views_section_open {
                    for view in &views {
                        table_list = table_list.child(render_item(view, cx));
                    }
                }
            }
        }

        let header_border = if islands {
            tokens.border_subtle
        } else {
            p.border
        };
        div()
            .w(px(self.effective_sidebar_width()))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.panel)))
            .child(
                div()
                    .p_2p5()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(header_border))
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .debug_selector(|| "db-connection-select".into())
                                    .child(self.connection_select.clone()),
                            )
                            .when_some(active_id, |row, _| {
                                row.child(
                                    IconButton::new(Icon::More, "连接操作")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("db-connection-menu")
                                        .debug_selector(|| "db-connection-menu".into())
                                        .flex_shrink_0()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                                cx.stop_propagation();
                                                this.connection_menu = Some(event.position);
                                                cx.notify();
                                            }),
                                        ),
                                )
                            }),
                    )
                    .when(!self.databases.is_empty(), |col| {
                        col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    Icon::Database
                                        .render(13.)
                                        .text_color(rgb(p.text_muted))
                                        .flex_shrink_0(),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .debug_selector(|| "db-database-select".into())
                                        .child(self.database_select.clone()),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .px_2p5()
                    .py_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.search_input(&self.table_filter)),
                    )
                    .child(
                        IconButton::new(Icon::Refresh, "刷新表列表")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .flex_shrink_0()
                            .debug_selector(|| "db-refresh-tables".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(id) = this.active_connection {
                                    this.connect_and_load(id, cx);
                                }
                            })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(table_list)
                    .child(
                        ScrollFade::new(p.panel)
                            .from_scroll(&self.tables_scroll)
                            .height(16.)
                            .render(),
                    ),
            )
    }

    fn workspace_status(&self) -> gpui_glint::components::WorkspaceStatusBar {
        let mut path = vec!["数据库"];
        if let Some(connection) = self.active_config() {
            path.push(&connection.name);
        }
        if let Some(database) = &self.selected_database {
            path.push(database);
        }
        if self.tab != WorkspaceTab::Query
            && let Some(table) = &self.selected_table
        {
            path.push(table);
        }
        let status = if self.loading {
            "加载中".to_owned()
        } else if self.error.is_some() {
            "操作失败".to_owned()
        } else if self.active_connection.is_none() {
            "未选择连接".to_owned()
        } else {
            match self.tab {
                WorkspaceTab::Browse => self.browse_result.as_ref().map_or_else(
                    || format!("{} 张表", self.tables.len()),
                    |result| format!("浏览  ·  本页 {} 行", result.rows.len()),
                ),
                WorkspaceTab::Structure => {
                    format!("表结构  ·  {} 个字段", self.structure_columns.len())
                }
                WorkspaceTab::Query => self.query_result.as_ref().map_or_else(
                    || "SQL 查询".to_owned(),
                    |result| {
                        format!(
                            "SQL  ·  {} 行  ·  {} ms",
                            result.rows.len(),
                            result.elapsed_ms
                        )
                    },
                ),
            }
        };
        gpui_glint::components::WorkspaceStatusBar::text(path.join("  ›  "), status)
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme.palette();
        let split = self.host_split_pane;
        let conn_summary = self.active_config().map(|conn| {
            if let Some(db) = &self.selected_database {
                format!("{} / {}", conn.name, db)
            } else {
                conn.name.clone()
            }
        });

        div()
            .size_full()
            .flex()
            .items_center()
            .when(split, |d| d.gap_1p5().pr_1())
            .when(!split, |d| d.gap_2().pr_3())
            .text_size(px(12.))
            .child(
                IconButton::new(Icon::Sidebar, "展开或收起数据源导航")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .id("db-topbar-sidebar")
                    .flex_shrink_0()
                    .when(self.sidebar_visible, |b| b.text_color(rgb(p.text)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_visible = !this.sidebar_visible;
                        cx.notify();
                    })),
            )
            .when_some(conn_summary, |bar, summary| {
                bar.child(
                    div()
                        .id("db-topbar-conn-status")
                        .min_w_0()
                        .flex_shrink_1()
                        .px_2()
                        .py(px(3.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .child(
                            div()
                                .size(px(6.))
                                .rounded_full()
                                .flex_shrink_0()
                                .bg(rgb(0x22c55e)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(p.text))
                                .child(summary),
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !this.sidebar_visible {
                                this.sidebar_visible = true;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(if split {
                div().flex_1().min_w_0().into_any_element()
            } else {
                gpui_glint::components::window_drag_region().into_any_element()
            })
            .child(
                div().flex_shrink_0().child(
                    Button::new(if split { "SQL" } else { "新建 SQL" })
                        .icon(Icon::Sql)
                        .kind(ButtonKind::Glass)
                        .size(if split {
                            ButtonSize::Mini
                        } else {
                            ButtonSize::Small
                        })
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "db-new-sql-tab".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_sql_tab(cx);
                        })),
                ),
            )
            .child(
                div().flex_shrink_0().child(
                    Button::new(if split { "新建" } else { "新建连接" })
                        .kind(ButtonKind::Primary)
                        .size(if split {
                            ButtonSize::Mini
                        } else {
                            ButtonSize::Small
                        })
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "db-create-connection".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                ),
            )
            .into_any_element()
    }

    fn search_input(&self, entry: &Entity<TextEntry>) -> gpui::Div {
        SearchInput::new("")
            .pill()
            .full_width()
            .theme(self.theme)
            .control(entry.clone())
            .render()
    }

    fn local_search_bar(
        &self,
        input: &Entity<TextEntry>,
        table: &Entity<DataTable>,
        total: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let count = table.read(cx).matching_row_count();
        let entry = input.clone();
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_2()
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.search_input(input))
                    .on_key_down(cx.listener(move |_, event: &gpui::KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" && !entry.read(cx).is_composing() {
                            entry.update(cx, |e, cx| e.set_value("", cx));
                            cx.stop_propagation();
                        }
                    })),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(self.theme.palette().text_muted))
                    .child(format!("匹配 {count} / {total} 行")),
            )
            .when(!input.read(cx).value().is_empty(), |bar| {
                let input = input.clone();
                bar.child(
                    Button::new("清空")
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            input.update(cx, |e, cx| e.set_value("", cx))
                        })),
                )
            })
    }

    fn render_main(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let islands = self.theme.uses_floating_islands();
        if self.active_connection.is_none() {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(Icon::Database.render(36.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child("数据库管理"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("支持 SQLite、MySQL 与 PostgreSQL 连接、表浏览与 SQL 查询"),
                )
                .child(
                    Button::new("新建数据库连接")
                        .kind(ButtonKind::Primary)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_connection(DbKind::Sqlite, cx);
                        })),
                );
        }

        let header_border = if islands {
            self.theme.tokens().border_subtle
        } else {
            p.border
        };

        let weak_tab = cx.entity().downgrade();
        let body: gpui::AnyElement = if self.open_tabs.is_empty() && self.tab != WorkspaceTab::Query {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2p5()
                .child(Icon::Table.render(28.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(rgb(p.text_muted))
                        .child("从左侧选择一张表，或点击右上角新建 SQL 查询"),
                )
                .child(
                    Button::new("新建 SQL 查询")
                        .icon(Icon::Sql)
                        .kind(ButtonKind::Glass)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.open_new_sql_tab(cx);
                        })),
                )
                .into_any_element()
        } else {
            match self.tab {
                WorkspaceTab::Browse | WorkspaceTab::Structure => {
                    let mode_index = if self.tab == WorkspaceTab::Structure {
                        1
                    } else {
                        0
                    };
                    let mode_switch = SegmentedControl::new([
                        SegmentOption::new("数据").debug_selector("db-tab-browse"),
                        SegmentOption::new("结构").debug_selector("db-tab-structure"),
                    ])
                    .id("db-workspace-tabs")
                    .compact()
                    .selected(mode_index)
                    .theme(self.theme)
                    .on_change(move |idx, _, cx| {
                        let _ = weak_tab.update(cx, |this, cx| {
                            this.tab = if idx == 1 {
                                WorkspaceTab::Structure
                            } else {
                                WorkspaceTab::Browse
                            };
                            cx.notify();
                        });
                    });

                    let mut content = div().flex_1().min_h_0().flex().flex_col();
                    if self.selected_table.is_some() {
                        let mut toolbar = div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_2()
                            .py_1p5()
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(rgb(header_border))
                            .child(div().flex_shrink_0().child(mode_switch));

                        if self.tab == WorkspaceTab::Browse {
                            let pending = self.draft_filter(cx) != self.applied_filter;
                            let has_rows = self
                                .browse_result
                                .as_ref()
                                .is_some_and(|r| !r.rows.is_empty());
                            let has_filter = !self.row_search.read(cx).value().is_empty()
                                || !self.applied_filter.keyword.is_empty()
                                || self.applied_filter.column.is_some();
                            let split = self.host_split_pane;
                            toolbar = toolbar
                                .child(
                                    div()
                                        .debug_selector(|| "db-field-select".into())
                                        .when(split, |d| d.w(px(92.)))
                                        .when(!split, |d| d.w(px(132.)))
                                        .flex_shrink_0()
                                        .child(self.field_select.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.search_input(&self.row_search))
                                        .on_key_down(cx.listener(
                                            |this, event: &gpui::KeyDownEvent, _, cx| {
                                                if this.row_search.read(cx).is_composing() {
                                                    return;
                                                }
                                                match event.keystroke.key.as_str() {
                                                    "enter" => this.search_rows(false, cx),
                                                    "escape" => this.search_rows(true, cx),
                                                    _ => return,
                                                }
                                                cx.stop_propagation();
                                            },
                                        )),
                                )
                                .child(
                                    div().flex_shrink_0().child(
                                        Button::new(if pending { "应用" } else { "搜索" })
                                            .kind(ButtonKind::Primary)
                                            .size(if split {
                                                ButtonSize::Mini
                                            } else {
                                                ButtonSize::Small
                                            })
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "db-apply-filter".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.search_rows(false, cx)
                                            })),
                                    ),
                                )
                                .when(!split, |bar| {
                                    bar.child(
                                        div().flex_shrink_0().child(
                                            Button::new("重置")
                                                .kind(ButtonKind::Glass)
                                                .size(ButtonSize::Small)
                                                .theme(self.theme)
                                                .render()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.search_rows(true, cx)
                                                })),
                                        ),
                                    )
                                })
                                .when(split && has_filter, |bar| {
                                    bar.child(
                                        IconButton::new(Icon::Close, "重置筛选")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .id("db-reset-filter")
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.search_rows(true, cx)
                                            })),
                                    )
                                })
                                .child(
                                    IconButton::new(Icon::Refresh, "刷新当前表")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("db-refresh-active-table")
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reload_active_table(cx);
                                        })),
                                )
                                .when(has_rows, |bar| {
                                    bar.child(
                                        IconButton::new(Icon::Download, "复制当前页 CSV")
                                            .plain()
                                            .theme(self.theme)
                                            .render()
                                            .id("db-export-csv")
                                            .flex_shrink_0()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.copy_result_csv(CellMenuSource::Browse, cx);
                                            })),
                                    )
                                });
                        } else {
                            let input = self.structure_search.clone();
                            let count = self
                                .structure_table
                                .as_ref()
                                .map_or(self.structure_columns.len(), |t| {
                                    t.read(cx).matching_row_count()
                                });
                            let total = self.structure_columns.len();
                            toolbar = toolbar
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(self.search_input(&self.structure_search))
                                        .on_key_down(cx.listener(
                                            move |_, event: &gpui::KeyDownEvent, _, cx| {
                                                if event.keystroke.key == "escape"
                                                    && !input.read(cx).is_composing()
                                                {
                                                    input.update(cx, |e, cx| e.set_value("", cx));
                                                    cx.stop_propagation();
                                                }
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.5))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("{count} / {total} 列")),
                                )
                                .child(
                                    IconButton::new(Icon::Refresh, "刷新表结构")
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .id("db-refresh-structure")
                                        .flex_shrink_0()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.reload_active_table(cx);
                                        })),
                                );
                        }
                        content = content.child(toolbar);
                    }

                    if let Some(link_banner) = self.link_header(cx) {
                        content = content.child(
                            div()
                                .px_2p5()
                                .py_1()
                                .flex_shrink_0()
                                .border_b_1()
                                .border_color(rgb(header_border))
                                .bg(rgb(p.accent_tint))
                                .child(link_banner),
                        );
                    }

                    if self.tab == WorkspaceTab::Browse {
                        if let Some(table) = &self.browse_table {
                            content = content.child(div().flex_1().min_h_0().child(table.clone()));
                            if let Some(res) = &self.browse_result {
                                let weak = cx.entity().downgrade();
                                let weak_size = cx.entity().downgrade();
                                content = content.child(
                                    PaginationBar::new(
                                        self.browse_page,
                                        self.browse_page_size,
                                        res.rows.len(),
                                    )
                                    .total_items(res.total_rows)
                                    .compact(self.host_split_pane)
                                    .theme(self.theme)
                                    .on_page_change(move |next_page, _, cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.browse_page = next_page;
                                            this.reload_active_table(cx);
                                        });
                                    })
                                    .on_page_size_change(move |next_size, _, cx| {
                                        let _ = weak_size.update(cx, |this, cx| {
                                            this.browse_page_size = next_size;
                                            this.browse_page = 1;
                                            this.reload_active_table(cx);
                                        });
                                    })
                                    .render(),
                                );
                            }
                        } else {
                            content = content.child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(if self.loading {
                                        "正在加载数据…".to_owned()
                                    } else {
                                        self.error
                                            .clone()
                                            .unwrap_or_else(|| "从左侧选择一张表查看数据".into())
                                    }),
                            );
                        }
                    } else if let Some(table) = &self.structure_table {
                        content = content.child(div().flex_1().min_h_0().child(table.clone()));
                    } else {
                        content = content.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child("从左侧选择一张表查看字段结构"),
                        );
                    }
                    content.into_any_element()
                }
                WorkspaceTab::Query => {
                    let stats = self.query_result.as_ref().map(|r| {
                        if let Some(msg) = &r.message {
                            format!("{msg} · {} ms", r.elapsed_ms)
                        } else {
                            format!("返回 {} 行 · 耗时 {} ms", r.rows.len(), r.elapsed_ms)
                        }
                    });
                    let has_rows = self
                        .query_result
                        .as_ref()
                        .is_some_and(|r| !r.rows.is_empty());
                    let run_label = if cfg!(target_os = "macos") {
                        "执行 SQL (⌘↵)"
                    } else {
                        "执行 SQL (Ctrl↵)"
                    };
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .h(px(self.query_editor_height))
                                .flex_shrink_0()
                                .flex()
                                .flex_col()
                                .p_2()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            Button::new(run_label)
                                                .icon(Icon::Play)
                                                .kind(ButtonKind::Primary)
                                                .size(ButtonSize::Small)
                                                .theme(self.theme)
                                                .render()
                                                .debug_selector(|| "db-run-sql".into())
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.run_sql_query(cx);
                                                })),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .when_some(stats, |row, text| {
                                                    row.child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(rgb(p.text_muted))
                                                            .child(text),
                                                    )
                                                })
                                                .when(has_rows, |row| {
                                                    row.child(
                                                        Button::new("复制 CSV")
                                                            .icon(Icon::Download)
                                                            .kind(ButtonKind::Glass)
                                                            .size(ButtonSize::Mini)
                                                            .theme(self.theme)
                                                            .render()
                                                            .on_click(cx.listener(
                                                                |this, _, _, cx| {
                                                                    this.copy_result_csv(
                                                                        CellMenuSource::Query,
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_h_0()
                                        .on_key_down(cx.listener(
                                            |this, event: &gpui::KeyDownEvent, _, cx| {
                                                let mods = event.keystroke.modifiers;
                                                if event.keystroke.key == "enter"
                                                    && (mods.platform || mods.control)
                                                {
                                                    this.run_sql_query(cx);
                                                    cx.stop_propagation();
                                                }
                                            },
                                        ))
                                        .child(self.sql_editor.clone()),
                                ),
                        )
                        .child(
                            ResizableDivider::vertical("db-query-split")
                                .theme(self.theme)
                                .dragging(self.query_split_resize.is_some())
                                .on_drag_start(cx.listener(
                                    |this, event: &gpui::MouseDownEvent, _, cx| {
                                        this.query_split_resize =
                                            Some((event.position.y, this.query_editor_height));
                                        cx.stop_propagation();
                                    },
                                )),
                        )
                        .when_some(self.query_table.as_ref(), |body, table| {
                            let total = self.query_result.as_ref().map_or(0, |r| r.rows.len());
                            body.child(self.local_search_bar(&self.query_search, table, total, cx))
                        })
                        .child(div().flex_1().min_h_0().child(
                            if let Some(table) = &self.query_table {
                                table.clone().into_any_element()
                            } else if let Some(err) = &self.error {
                                div()
                                    .m_2()
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(rgb(p.surface_subtle))
                                    .text_size(px(12.))
                                    .text_color(rgb(0xd9342b))
                                    .child(err.clone())
                                    .into_any_element()
                            } else {
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child("输入 SQL 并点击“执行 SQL”查看结果")
                                    .into_any_element()
                            },
                        ))
                        .into_any_element()
                }
            }
        };

        let weak_select = cx.entity().downgrade();
        let weak_close = cx.entity().downgrade();
        let weak_add = cx.entity().downgrade();
        let tab_items: Vec<ClosableTab> = self
            .open_tabs
            .iter()
            .map(|open| match &open.kind {
                OpenDbTabKind::Table(state) => {
                    let is_active = self.active_tab_id == Some(open.id);
                    let in_structure = if is_active {
                        self.tab == WorkspaceTab::Structure
                    } else {
                        state.view_mode == TableViewMode::Structure
                    };
                    let mut tab = ClosableTab::new(open.id, state.table.clone()).icon(
                        if state.is_view {
                            Icon::Eye
                        } else {
                            Icon::Table
                        },
                    );
                    if in_structure {
                        tab = tab.badge("结构");
                    }
                    tab
                }
                OpenDbTabKind::Sql(state) => {
                    ClosableTab::new(open.id, state.title.clone()).icon(Icon::Sql)
                }
            })
            .collect();

        let tabs = ClosableTabs::new(tab_items)
            .variant(ClosableTabsVariant::DocumentPill)
            .selected(self.active_tab_id)
            .theme(self.theme)
            .fill_height()
            .content_padding(0.)
            .on_select(move |id, _, cx| {
                let _ = weak_select.update(cx, |this, cx| this.switch_to_tab(id, cx));
            })
            .on_close(move |id, _, cx| {
                let _ = weak_close.update(cx, |this, cx| this.close_tab(id, cx));
            })
            .on_add(move |_, cx| {
                let _ = weak_add.update(cx, |this, cx| this.open_new_sql_tab(cx));
            });
        let tabs = if self.loading {
            tabs.trailing(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .child("加载中…"),
                    ),
            )
        } else {
            tabs
        };
        let tabs = if let Some(active_id) = self.active_tab_id {
            tabs.content(active_id, body)
        } else {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.workspace)))
                .child(tabs.render())
                .child(body);
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!islands || self.shell.is_none(), |el| el.bg(rgb(p.workspace)))
            .child(tabs.render())
    }
}


mod render;
#[cfg(test)]
mod tests;
