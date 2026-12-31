use crate::agent_tools;
use crate::cell_editor_ui::{
    CellContextMenuRequest, CellDetailDialog, CellDetailEvent, CellEditorDialog, CellEditorEvent,
};
use crate::connection_dialog_ui::{ConnectionDialog, ConnectionDialogEvent};
use crate::driver::{self, RowFilter};
use crate::link_graph;
use crate::model::{ConnectionConfig, DbKind, TableInfo, WorkspaceTab};
use crate::sidebar_ui::{SchemaSidebar, SchemaSidebarEvent};
use crate::sql_tab_ui::{SqlTabEvent, SqlTabView};
use crate::storage::{self, Field, FieldLink};
use crate::table_tab_ui::{BrowseLocation, TableTabEvent, TableTabView, TableViewMode};
use gpui::{
    AppContext, ClipboardItem, Context, Entity, Pixels, Point, SharedString, Subscription, Window,
};
use gpui_glint::components::{ShellRenderer, TaskSlot, Toast, ToastHost, ToastKind};
use gpui_glint::theme::{ThemePreset, active_theme};
use std::path::PathBuf;
use uuid::Uuid;

pub(super) const SIDEBAR_MIN_WIDTH: f32 = 220.;
pub(super) const SIDEBAR_MAX_WIDTH: f32 = 460.;
const DEFAULT_PAGE_SIZE: usize = 50;

pub(super) enum OpenDbTabKind {
    Table(Entity<TableTabView>),
    Sql(Entity<SqlTabView>),
}

pub(super) struct OpenDbTab {
    pub(super) id: u64,
    pub(super) kind: OpenDbTabKind,
    _subscription: Subscription,
}

pub struct DbWorkbench {
    pub(super) shell: Option<ShellRenderer>,
    pub(super) host_split_pane: bool,
    storage_path: PathBuf,
    pub(super) connections: Vec<ConnectionConfig>,
    pub(super) active_connection: Option<Uuid>,
    pub(super) databases: Vec<String>,
    pub(super) selected_database: Option<String>,
    pub(super) tables: Vec<TableInfo>,
    pub(super) sidebar: Entity<SchemaSidebar>,
    pub(super) open_tabs: Vec<OpenDbTab>,
    pub(super) active_tab_id: Option<u64>,
    next_tab_id: u64,
    next_sql_seq: usize,
    pub(super) links: Vec<FieldLink>,
    pub(super) link_start: Option<Field>,
    pub(super) browse_history: Vec<BrowseLocation>,
    pub(super) sidebar_width: f32,
    pub(super) sidebar_visible: bool,
    pub(super) sidebar_resize: Option<(Pixels, f32)>,
    pub(super) error: Option<String>,
    pub(super) connection_dialog: Option<Entity<ConnectionDialog>>,
    pub(super) cell_editor: Option<Entity<CellEditorDialog>>,
    pub(super) cell_detail: Option<Entity<CellDetailDialog>>,
    pub(super) pending_delete: Option<Uuid>,
    pub(super) connection_menu: Option<Point<Pixels>>,
    pub(super) cell_menu: Option<CellContextMenuRequest>,
    pub(super) toasts: Entity<ToastHost>,
    load: TaskSlot,
    _dialog_sub: Option<Subscription>,
    _cell_editor_sub: Option<Subscription>,
    _cell_detail_sub: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl DbWorkbench {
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
        let active_connection = saved
            .active_connection
            .filter(|id| saved.connections.iter().any(|c| c.id == *id))
            .or_else(|| saved.connections.first().map(|c| c.id));
        let sidebar_width = saved
            .sidebar_width
            .unwrap_or(260.)
            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
        let hosted_in_shell = shell.is_some();
        let sidebar = cx.new(|cx| SchemaSidebar::new(sidebar_width, hosted_in_shell, cx));
        let toasts = cx.new(|_| ToastHost::new());

        let subscriptions = vec![cx.subscribe(&sidebar, |this, _, event: &SchemaSidebarEvent, cx| {
            match event {
                SchemaSidebarEvent::SelectConnection(id) => {
                    if this.active_connection != Some(*id) {
                        this.connect_and_load(*id, cx);
                    }
                }
                SchemaSidebarEvent::SelectDatabase(db) => {
                    this.select_database(db.clone(), cx);
                }
                SchemaSidebarEvent::SelectTable(table) => {
                    this.select_table(table.clone(), cx);
                }
                SchemaSidebarEvent::RefreshConnection => {
                    if let Some(id) = this.active_connection {
                        this.connect_and_load(id, cx);
                    }
                }
                SchemaSidebarEvent::OpenConnectionMenu(pos) => {
                    this.connection_menu = Some(*pos);
                    cx.notify();
                }
            }
        })];

        let mut workbench = Self {
            shell,
            host_split_pane: false,
            storage_path,
            connections: saved.connections,
            active_connection,
            databases: Vec::new(),
            selected_database: None,
            tables: Vec::new(),
            sidebar,
            open_tabs: Vec::new(),
            active_tab_id: None,
            next_tab_id: 1,
            next_sql_seq: 1,
            links: saved.links,
            link_start: None,
            browse_history: Vec::new(),
            sidebar_width,
            sidebar_visible: true,
            sidebar_resize: None,
            error: None,
            connection_dialog: None,
            cell_editor: None,
            cell_detail: None,
            pending_delete: None,
            connection_menu: None,
            cell_menu: None,
            toasts,
            load: TaskSlot::default(),
            _dialog_sub: None,
            _cell_editor_sub: None,
            _cell_detail_sub: None,
            _subscriptions: subscriptions,
        };

        workbench.sync_sidebar_connections(cx);
        if let Some(id) = workbench.active_connection {
            workbench.connect_and_load(id, cx);
        }
        workbench
    }

    pub(crate) fn theme(&self, cx: &gpui::App) -> ThemePreset {
        active_theme(cx)
    }

    pub fn set_host_split_pane(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.host_split_pane != split {
            self.host_split_pane = split;
            let width = self.effective_sidebar_width();
            self.sidebar.update(cx, |s, cx| s.set_width(width, cx));
            for open in &self.open_tabs {
                if let OpenDbTabKind::Table(tab) = &open.kind {
                    tab.update(cx, |t, cx| t.set_host_split_pane(split, cx));
                }
            }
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

    pub(super) fn active_config(&self) -> Option<&ConnectionConfig> {
        let id = self.active_connection?;
        self.connections.iter().find(|c| c.id == id)
    }

    pub(super) fn active_tab(&self) -> Option<&OpenDbTab> {
        let id = self.active_tab_id?;
        self.open_tabs.iter().find(|t| t.id == id)
    }

    pub(super) fn active_table_tab(&self) -> Option<Entity<TableTabView>> {
        match &self.active_tab()?.kind {
            OpenDbTabKind::Table(tab) => Some(tab.clone()),
            OpenDbTabKind::Sql(_) => None,
        }
    }

    pub(super) fn active_sql_tab(&self) -> Option<Entity<SqlTabView>> {
        match &self.active_tab()?.kind {
            OpenDbTabKind::Sql(tab) => Some(tab.clone()),
            OpenDbTabKind::Table(_) => None,
        }
    }

    pub(super) fn active_workspace_tab(&self, cx: &gpui::App) -> WorkspaceTab {
        match self.active_tab().map(|t| &t.kind) {
            Some(OpenDbTabKind::Table(tab)) => match tab.read(cx).view_mode() {
                TableViewMode::Data => WorkspaceTab::Browse,
                TableViewMode::Structure => WorkspaceTab::Structure,
            },
            Some(OpenDbTabKind::Sql(_)) => WorkspaceTab::Query,
            None => WorkspaceTab::Browse,
        }
    }

    pub(super) fn is_any_loading(&self, cx: &gpui::App) -> bool {
        self.load.is_loading()
            || self.open_tabs.iter().any(|open| match &open.kind {
                OpenDbTabKind::Table(tab) => tab.read(cx).is_loading(),
                OpenDbTabKind::Sql(tab) => tab.read(cx).is_loading(),
            })
    }

    pub(super) fn active_error(&self, cx: &gpui::App) -> Option<String> {
        if let Some(err) = &self.error {
            return Some(err.clone());
        }
        match self.active_tab().map(|t| &t.kind) {
            Some(OpenDbTabKind::Table(tab)) => tab.read(cx).error().map(str::to_owned),
            Some(OpenDbTabKind::Sql(tab)) => tab.read(cx).error().map(str::to_owned),
            None => None,
        }
    }

    pub(super) fn persist(&self) {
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

    pub(super) fn push_toast(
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

    pub(super) fn sync_sidebar_connections(&self, cx: &mut Context<Self>) {
        self.sidebar.update(cx, |s, cx| {
            s.set_connections(&self.connections, self.active_connection, cx);
        });
    }

    pub(super) fn sync_sidebar_schema(&self, cx: &mut Context<Self>) {
        self.sidebar.update(cx, |s, cx| {
            s.set_schema_state(
                self.databases.clone(),
                self.selected_database.clone(),
                self.tables.clone(),
                self.load.is_loading(),
                cx,
            );
        });
    }

    pub(super) fn sync_sidebar_tabs(&self, cx: &mut Context<Self>) {
        let active_table = self
            .active_table_tab()
            .map(|tab| tab.read(cx).table_name().to_owned());
        let is_query = matches!(
            self.active_tab().map(|t| &t.kind),
            Some(OpenDbTabKind::Sql(_))
        );
        let open_table_names: Vec<String> = self
            .open_tabs
            .iter()
            .filter_map(|open| match &open.kind {
                OpenDbTabKind::Table(tab) => Some(tab.read(cx).table_name().to_owned()),
                OpenDbTabKind::Sql(_) => None,
            })
            .collect();
        self.sidebar.update(cx, |s, cx| {
            s.set_tab_state(active_table, open_table_names, is_query, cx);
        });
    }

    fn link_columns_for_table(&self, table: &str) -> Vec<String> {
        let Some(conn_id) = self.active_connection else {
            return Vec::new();
        };
        link_graph::linked_columns_for_table(
            &self.links,
            conn_id,
            self.selected_database.as_deref(),
            table,
        )
    }

    pub(super) fn linked_targets(&self, table: &str, column: &str) -> Vec<Field> {
        let Some(conn_id) = self.active_connection else {
            return Vec::new();
        };
        link_graph::linked_targets(
            &self.links,
            conn_id,
            self.selected_database.as_deref(),
            table,
            column,
        )
    }

    pub(super) fn sync_link_context_to_tabs(&self, cx: &mut Context<Self>) {
        let prev_table = self.browse_history.last().map(|loc| loc.table.clone());
        let link_start = self.link_start.clone();
        for open in &self.open_tabs {
            if let OpenDbTabKind::Table(tab) = &open.kind {
                let table_name = tab.read(cx).table_name().to_owned();
                let link_cols = self.link_columns_for_table(&table_name);
                tab.update(cx, |t, cx| {
                    t.set_link_context(link_cols, link_start.clone(), prev_table.clone(), cx);
                });
            }
        }
    }

    fn clear_workspace_tabs_and_overlays(&mut self, cx: &mut Context<Self>) {
        self.cell_menu = None;
        self.close_cell_editor(cx);
        self.cell_detail = None;
        self._cell_detail_sub = None;
        self.link_start = None;
        self.browse_history.clear();
        self.open_tabs.clear();
        self.active_tab_id = None;
        self.next_sql_seq = 1;
        self.connection_menu = None;
        self.sync_sidebar_tabs(cx);
    }

    pub fn open_new_connection(&mut self, kind: DbKind, cx: &mut Context<Self>) {
        let seq = self.connections.len() + 1;
        let dialog = cx.new(|cx| ConnectionDialog::new_connection(kind, seq, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &ConnectionDialogEvent, cx| {
            match event {
                ConnectionDialogEvent::Saved(config) => this.handle_connection_saved(config.clone(), cx),
                ConnectionDialogEvent::Closed => {
                    this.connection_dialog = None;
                    this._dialog_sub = None;
                    cx.notify();
                }
                ConnectionDialogEvent::Toast(msg, kind) => {
                    this.push_toast(msg.clone(), *kind, cx);
                }
            }
        });
        self.connection_dialog = Some(dialog);
        self._dialog_sub = Some(sub);
        cx.notify();
    }

    pub fn open_edit_connection(&mut self, id: Uuid, cx: &mut Context<Self>) {
        let Some(cfg) = self.connections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let dialog = cx.new(|cx| ConnectionDialog::edit_connection(&cfg, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &ConnectionDialogEvent, cx| {
            match event {
                ConnectionDialogEvent::Saved(config) => this.handle_connection_saved(config.clone(), cx),
                ConnectionDialogEvent::Closed => {
                    this.connection_dialog = None;
                    this._dialog_sub = None;
                    cx.notify();
                }
                ConnectionDialogEvent::Toast(msg, kind) => {
                    this.push_toast(msg.clone(), *kind, cx);
                }
            }
        });
        self.connection_dialog = Some(dialog);
        self._dialog_sub = Some(sub);
        cx.notify();
    }

    fn handle_connection_saved(&mut self, config: ConnectionConfig, cx: &mut Context<Self>) {
        let id = config.id;
        if let Some(existing) = self.connections.iter_mut().find(|c| c.id == id) {
            *existing = config;
        } else {
            self.connections.push(config);
        }
        self.connection_dialog = None;
        self._dialog_sub = None;
        self.active_connection = Some(id);
        self.sync_sidebar_connections(cx);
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
        link_graph::remove_connection_links(&mut self.links, id);
        self.connections.retain(|c| c.id != id);
        if self.active_connection == Some(id) {
            self.load.cancel();
            self.error = None;
            self.active_connection = self.connections.first().map(|c| c.id);
            self.databases.clear();
            self.selected_database = None;
            self.tables.clear();
            self.clear_workspace_tabs_and_overlays(cx);
            self.sync_sidebar_connections(cx);
            self.sync_sidebar_schema(cx);
            if let Some(next) = self.active_connection {
                self.connect_and_load(next, cx);
            }
        } else {
            self.sync_sidebar_connections(cx);
        }
        self.persist();
        cx.notify();
    }

    pub fn connect_and_load(&mut self, id: Uuid, cx: &mut Context<Self>) {
        self.active_connection = Some(id);
        self.sync_sidebar_connections(cx);
        self.persist();
        let Some(config) = self.active_config().cloned() else {
            return;
        };
        let generation = self.load.begin();
        self.error = None;
        self.databases.clear();
        self.tables.clear();
        self.selected_database =
            (!config.database.trim().is_empty()).then(|| config.database.trim().to_owned());
        self.clear_workspace_tabs_and_overlays(cx);
        self.sync_sidebar_schema(cx);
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
                if !this.load.finish(generation) {
                    return;
                }
                match outcome {
                    Ok((dbs, chosen_db, tables)) => {
                        this.databases = dbs;
                        this.selected_database = chosen_db;
                        this.tables = tables;
                        this.sync_sidebar_schema(cx);
                        if let Some(first) = this.tables.first().map(|t| t.name.clone()) {
                            this.select_table(first, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.sidebar.update(cx, |s, cx| s.set_loading(false, cx));
                        this.push_toast(err, ToastKind::Error, cx);
                        cx.notify();
                    }
                }
            });
        });
        self.load.attach(generation, task);
    }

    pub fn select_database(&mut self, database: String, cx: &mut Context<Self>) {
        if self.selected_database.as_deref() == Some(database.as_str()) {
            return;
        }
        self.selected_database = Some(database.clone());
        let Some(config) = self.active_config().cloned() else {
            return;
        };
        let generation = self.load.begin();
        self.error = None;
        self.tables.clear();
        self.clear_workspace_tabs_and_overlays(cx);
        self.sync_sidebar_schema(cx);
        cx.notify();

        let task = cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { driver::list_tables(&config, Some(&database)) })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if !this.load.finish(generation) {
                    return;
                }
                match outcome {
                    Ok(tables) => {
                        this.tables = tables;
                        this.sync_sidebar_schema(cx);
                        if let Some(first) = this.tables.first().map(|t| t.name.clone()) {
                            this.select_table(first, cx);
                        } else {
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        this.error = Some(err.clone());
                        this.sidebar.update(cx, |s, cx| s.set_loading(false, cx));
                        this.push_toast(err, ToastKind::Error, cx);
                        cx.notify();
                    }
                }
            });
        });
        self.load.attach(generation, task);
    }

    fn ensure_table_tab(&mut self, table: String, cx: &mut Context<Self>) -> Entity<TableTabView> {
        if let Some((id, entity)) = self.open_tabs.iter().find_map(|open| match &open.kind {
            OpenDbTabKind::Table(tab) if tab.read(cx).table_name() == table => {
                Some((open.id, tab.clone()))
            }
            _ => None,
        }) {
            self.active_tab_id = Some(id);
            self.cell_menu = None;
            self.close_cell_editor(cx);
            self.sync_sidebar_tabs(cx);
            return entity;
        }
        let Some(config) = self.active_config().cloned() else {
            unreachable!("ensure_table_tab called without active connection");
        };
        let is_view = self
            .tables
            .iter()
            .any(|info| info.name == table && info.is_view);
        let db = self.selected_database.clone();
        let host_split_pane = self.host_split_pane;
        let link_cols = self.link_columns_for_table(&table);
        let link_start = self.link_start.clone();
        let prev_table = self.browse_history.last().map(|loc| loc.table.clone());
        let entity = cx.new(|cx| {
            TableTabView::new(
                config,
                db,
                table,
                is_view,
                DEFAULT_PAGE_SIZE,
                host_split_pane,
                link_cols,
                link_start,
                prev_table,
                cx,
            )
        });
        let sub = cx.subscribe(&entity, |this, _, event: &TableTabEvent, cx| match event {
            TableTabEvent::OpenCellMenu(req) => {
                this.cell_menu = Some(req.clone());
                cx.notify();
            }
            TableTabEvent::CancelLink => {
                this.link_start = None;
                this.sync_link_context_to_tabs(cx);
                cx.notify();
            }
            TableTabEvent::NavigateBack => {
                this.navigate_back(cx);
            }
            TableTabEvent::Toast(msg, kind) => {
                this.push_toast(msg.clone(), *kind, cx);
            }
            TableTabEvent::StatusChanged => {
                cx.notify();
            }
        });
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.open_tabs.push(OpenDbTab {
            id,
            kind: OpenDbTabKind::Table(entity.clone()),
            _subscription: sub,
        });
        self.active_tab_id = Some(id);
        self.cell_menu = None;
        self.close_cell_editor(cx);
        self.sync_sidebar_tabs(cx);
        entity
    }

    pub fn select_table(&mut self, table: String, cx: &mut Context<Self>) {
        if self.active_config().is_none() {
            return;
        }
        self.browse_history.clear();
        let entity = self.ensure_table_tab(table, cx);
        self.sync_link_context_to_tabs(cx);
        entity.update(cx, |t, cx| t.clear_exact_filter_and_reload(cx));
        cx.notify();
    }

    pub fn reload_active_table(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_table_tab() {
            tab.update(cx, |t, cx| t.reload(cx));
        }
    }

    pub fn switch_to_tab(&mut self, id: u64, cx: &mut Context<Self>) {
        if self.active_tab_id == Some(id) || !self.open_tabs.iter().any(|t| t.id == id) {
            return;
        }
        self.active_tab_id = Some(id);
        self.cell_menu = None;
        self.close_cell_editor(cx);
        if let Some(tab) = self.active_table_tab() {
            tab.update(cx, |t, cx| t.reload_if_empty(cx));
        }
        self.sync_sidebar_tabs(cx);
        cx.notify();
    }

    pub fn open_new_sql_tab(&mut self, cx: &mut Context<Self>) {
        let default_sql = if let Some(table) = self
            .active_table_tab()
            .map(|t| t.read(cx).table_name().to_owned())
        {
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
        let config = self.active_config().cloned();
        let db = self.selected_database.clone();
        let entity = cx.new(|cx| SqlTabView::new(title, default_sql, config, db, cx));
        let sub = cx.subscribe(&entity, |this, _, event: &SqlTabEvent, cx| match event {
            SqlTabEvent::OpenCellMenu(req) => {
                this.cell_menu = Some(req.clone());
                cx.notify();
            }
            SqlTabEvent::Toast(msg, kind) => {
                this.push_toast(msg.clone(), *kind, cx);
            }
            SqlTabEvent::StatusChanged => {
                cx.notify();
            }
        });
        self.open_tabs.push(OpenDbTab {
            id,
            kind: OpenDbTabKind::Sql(entity),
            _subscription: sub,
        });
        self.active_tab_id = Some(id);
        self.cell_menu = None;
        self.close_cell_editor(cx);
        self.sync_sidebar_tabs(cx);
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
            self.close_cell_editor(cx);
            if let Some(next_id) = self
                .open_tabs
                .get(idx.min(self.open_tabs.len().saturating_sub(1)))
                .map(|t| t.id)
            {
                self.active_tab_id = Some(next_id);
                if let Some(tab) = self.active_table_tab() {
                    tab.update(cx, |t, cx| t.reload_if_empty(cx));
                }
            }
        }
        self.sync_sidebar_tabs(cx);
        cx.notify();
    }

    pub fn run_sql_query(&mut self, cx: &mut Context<Self>) {
        if let Some(sql_tab) = self.active_sql_tab() {
            sql_tab.update(cx, |t, cx| t.run_query(cx));
        } else {
            self.push_toast("请先创建并选择一个 SQL 标签页", ToastKind::Warning, cx);
        }
    }

    pub(super) fn toggle_link(&mut self, from: Field, to: Field, cx: &mut Context<Self>) {
        self.cell_menu = None;
        self.link_start = None;
        let Some(connection) = self.active_connection else {
            return;
        };
        let left_table = from.table.clone();
        let right_table = to.table.clone();
        let old = self.links.clone();
        let added = match link_graph::toggle_link(
            &mut self.links,
            connection,
            self.selected_database.clone(),
            from,
            to,
        ) {
            Ok(added) => added,
            Err(_) => {
                self.sync_link_context_to_tabs(cx);
                cx.notify();
                return;
            }
        };
        if let Err(error) = self.save_workspace() {
            self.links = old;
            self.push_toast(error, ToastKind::Error, cx);
        } else {
            self.push_toast(
                if added {
                    "已建立双向关联，右键单元格即可跳转"
                } else {
                    "已解除字段关联"
                },
                ToastKind::Success,
                cx,
            );
            self.sync_link_context_to_tabs(cx);
            for open in &self.open_tabs {
                if self.active_tab_id == Some(open.id) {
                    continue;
                }
                if let OpenDbTabKind::Table(tab) = &open.kind {
                    let name = tab.read(cx).table_name().to_owned();
                    if name == left_table || name == right_table {
                        tab.update(cx, |t, cx| t.invalidate_browse_cache(cx));
                    }
                }
            }
            if added {
                self.reload_active_table(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn follow_link(&mut self, target: Field, cx: &mut Context<Self>) {
        let Some(menu) = self.cell_menu.take() else {
            return;
        };
        let Some(active_tab) = self.active_table_tab() else {
            return;
        };
        let Some(value) = menu.link_value else {
            self.push_toast(
                "无法跳转，字段为 NULL 或无法读取完整值",
                ToastKind::Warning,
                cx,
            );
            cx.notify();
            return;
        };
        if !self.tables.iter().any(|t| t.name == target.table) {
            self.push_toast("关联表不存在，请检查关联配置", ToastKind::Warning, cx);
            cx.notify();
            return;
        }
        let origin = active_tab.read(cx).current_location();
        let page_size = origin.size;
        self.browse_history.push(origin);
        let target_tab = self.ensure_table_tab(target.table.clone(), cx);
        self.sync_link_context_to_tabs(cx);
        target_tab.update(cx, |t, cx| {
            t.apply_location(
                BrowseLocation {
                    table: target.table,
                    filter: RowFilter {
                        keyword: value,
                        column: Some(target.column),
                        exact: true,
                    },
                    page: 1,
                    size: page_size,
                },
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn navigate_back(&mut self, cx: &mut Context<Self>) {
        let Some(prev) = self.browse_history.pop() else {
            return;
        };
        let tab = self.ensure_table_tab(prev.table.clone(), cx);
        self.sync_link_context_to_tabs(cx);
        tab.update(cx, |t, cx| t.apply_location(prev, cx));
        cx.notify();
    }

    pub(super) fn close_cell_editor(&mut self, cx: &gpui::App) {
        if self
            .cell_editor
            .as_ref()
            .is_some_and(|editor| !editor.read(cx).is_saving())
        {
            self.cell_editor = None;
            self._cell_editor_sub = None;
        }
    }

    pub(super) fn open_cell_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(req) = self.cell_menu.take() else {
            return;
        };
        let (Some(update), Some(table), Some(config)) =
            (req.editable, req.table, self.active_config().cloned())
        else {
            return;
        };
        let database = self.selected_database.clone();
        let dialog = cx.new(|cx| CellEditorDialog::new(config, database, table, update, window, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &CellEditorEvent, cx| match event {
            CellEditorEvent::Saved {
                config,
                database,
                table,
            } => {
                this.cell_editor = None;
                this._cell_editor_sub = None;
                this.push_toast("单元格已保存", ToastKind::Success, cx);
                if this.active_config() == Some(config)
                    && &this.selected_database == database
                    && this
                        .active_table_tab()
                        .is_some_and(|tab| tab.read(cx).table_name() == table.as_str())
                {
                    this.reload_active_table(cx);
                }
                cx.notify();
            }
            CellEditorEvent::Closed => {
                this.cell_editor = None;
                this._cell_editor_sub = None;
                cx.notify();
            }
        });
        self.cell_editor = Some(dialog);
        self._cell_editor_sub = Some(sub);
        cx.notify();
    }

    pub(super) fn open_cell_detail(&mut self, title: String, value: String, cx: &mut Context<Self>) {
        let dialog = cx.new(|cx| CellDetailDialog::new(title, value, cx));
        let sub = cx.subscribe(&dialog, |this, _, event: &CellDetailEvent, cx| match event {
            CellDetailEvent::Copied => {
                this.push_toast("已复制单元格值", ToastKind::Success, cx);
                cx.notify();
            }
            CellDetailEvent::Closed => {
                this.cell_detail = None;
                this._cell_detail_sub = None;
                cx.notify();
            }
        });
        self.cell_detail = Some(dialog);
        self._cell_detail_sub = Some(sub);
        self.cell_menu = None;
        cx.notify();
    }

    pub(super) fn copy_cell_value(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.cell_menu = None;
        self.push_toast("已复制单元格值", ToastKind::Success, cx);
        cx.notify();
    }

    pub(super) fn copy_row_json(&mut self, json: Option<String>, cx: &mut Context<Self>) {
        if let Some(text) = json {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.push_toast("已复制整行 JSON", ToastKind::Success, cx);
        }
        self.cell_menu = None;
        cx.notify();
    }
}
