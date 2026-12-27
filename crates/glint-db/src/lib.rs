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

}

mod cell_editing;
mod connections;
mod panels;
mod render;
mod tabs;
#[cfg(test)]
mod tests;
