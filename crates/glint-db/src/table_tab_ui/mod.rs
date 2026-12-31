mod views;

use crate::cell_editor_ui::{CellContextMenuRequest, CellMenuSource};
use crate::driver::{self, BrowseEdits, RowFilter};
use crate::model::{ColumnInfo, ConnectionConfig, QueryResult};
use crate::storage::Field;
use crate::table_format::{column_to_json, compute_column_layout, format_result_csv, row_to_json};
use gpui::{
    App, AppContext, ClipboardItem, Context, Entity, EventEmitter, SharedString, Subscription,
};
use gpui_glint::components::{
    DataTable, SearchInput, Select, SelectEvent, SelectOption, TableCell, TableColumn, TableEvent,
    TableRow, TaskSlot, TextEntry, ToastKind,
};
use gpui_glint::theme::ThemePreset;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableViewMode {
    #[default]
    Data,
    Structure,
}

#[derive(Clone)]
pub(crate) struct BrowseLocation {
    pub(crate) table: String,
    pub(crate) filter: RowFilter,
    pub(crate) page: usize,
    pub(crate) size: usize,
}

pub(crate) enum TableTabEvent {
    OpenCellMenu(CellContextMenuRequest),
    CancelLink,
    NavigateBack,
    Toast(SharedString, ToastKind),
    StatusChanged,
}

pub(crate) fn search_input(entry: &Entity<TextEntry>, theme: ThemePreset) -> gpui::Div {
    SearchInput::new("")
        .pill()
        .full_width()
        .theme(theme)
        .control(entry.clone())
        .render()
}

pub(crate) fn build_result_table(result: &QueryResult, cx: &mut App) -> Entity<DataTable> {
    let layout = compute_column_layout(result);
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
    })
}

pub(crate) fn build_structure_table(columns: &[ColumnInfo], cx: &mut App) -> Entity<DataTable> {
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
    })
}

pub(crate) fn filter_local_table(
    table: &Option<Entity<DataTable>>,
    input: &Entity<TextEntry>,
    cx: &mut App,
) {
    if let Some(table) = table {
        let query = input.read(cx).value().to_owned();
        table.update(cx, |t, cx| t.set_search_query(query, cx));
    }
}

pub struct TableTabView {
    config: ConnectionConfig,
    database: Option<String>,
    table: String,
    is_view: bool,
    view_mode: TableViewMode,
    host_split_pane: bool,
    row_search: Entity<TextEntry>,
    field_select: Entity<Select>,
    structure_search: Entity<TextEntry>,
    browse_page: usize,
    browse_page_size: usize,
    applied_filter: RowFilter,
    browse_result: Option<QueryResult>,
    browse_edits: Option<BrowseEdits>,
    browse_table: Option<Entity<DataTable>>,
    structure_columns: Vec<ColumnInfo>,
    structure_table: Option<Entity<DataTable>>,
    link_columns: Vec<String>,
    link_start: Option<Field>,
    prev_table: Option<String>,
    error: Option<String>,
    load: TaskSlot,
    _table_subscriptions: Vec<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<TableTabEvent> for TableTabView {}

impl TableTabView {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        config: ConnectionConfig,
        database: Option<String>,
        table: String,
        is_view: bool,
        page_size: usize,
        host_split_pane: bool,
        link_columns: Vec<String>,
        link_start: Option<Field>,
        prev_table: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let row_search = cx.new(|cx| TextEntry::new(cx, "输入关键词，回车搜索全表", ""));
        let structure_search = cx.new(|cx| TextEntry::new(cx, "搜索字段名、类型或默认值", ""));
        let field_select = cx.new(|cx| {
            Select::new([], cx)
                .placeholder("全部字段")
                .searchable(true)
                .full_width(true)
                .min_width(72.)
                .width(150.)
        });

        let subscriptions = vec![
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
            cx.observe(&structure_search, |this, input, cx| {
                filter_local_table(&this.structure_table, &input, cx);
                cx.notify();
            }),
        ];

        Self {
            config,
            database,
            table,
            is_view,
            view_mode: TableViewMode::Data,
            host_split_pane,
            row_search,
            field_select,
            structure_search,
            browse_page: 1,
            browse_page_size: page_size,
            applied_filter: RowFilter::default(),
            browse_result: None,
            browse_edits: None,
            browse_table: None,
            structure_columns: Vec::new(),
            structure_table: None,
            link_columns,
            link_start,
            prev_table,
            error: None,
            load: TaskSlot::default(),
            _table_subscriptions: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn table_name(&self) -> &str {
        &self.table
    }

    pub(crate) fn is_view(&self) -> bool {
        self.is_view
    }

    pub(crate) fn view_mode(&self) -> TableViewMode {
        self.view_mode
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.load.is_loading()
    }

    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub(crate) fn browse_result(&self) -> Option<&QueryResult> {
        self.browse_result.as_ref()
    }

    pub(crate) fn structure_columns(&self) -> &[ColumnInfo] {
        &self.structure_columns
    }

    #[cfg(test)]
    pub(crate) fn browse_edits(&self) -> Option<&BrowseEdits> {
        self.browse_edits.as_ref()
    }

    #[cfg(test)]
    pub(crate) fn row_search(&self) -> &Entity<TextEntry> {
        &self.row_search
    }

    pub(crate) fn current_location(&self) -> BrowseLocation {
        BrowseLocation {
            table: self.table.clone(),
            filter: self.applied_filter.clone(),
            page: self.browse_page,
            size: self.browse_page_size,
        }
    }

    pub(crate) fn set_host_split_pane(&mut self, split: bool, cx: &mut Context<Self>) {
        if self.host_split_pane != split {
            self.host_split_pane = split;
            cx.notify();
        }
    }

    pub(crate) fn set_link_context(
        &mut self,
        link_columns: Vec<String>,
        link_start: Option<Field>,
        prev_table: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.link_columns = link_columns;
        self.link_start = link_start;
        self.prev_table = prev_table;
        cx.notify();
    }

    pub(crate) fn invalidate_browse_cache(&mut self, cx: &mut Context<Self>) {
        self.browse_result = None;
        self.browse_edits = None;
        self.browse_table = None;
        cx.notify();
    }

    pub(crate) fn reload_if_empty(&mut self, cx: &mut Context<Self>) {
        if self.browse_result.is_none() && !self.load.is_loading() {
            self.reload(cx);
        }
    }

    pub(crate) fn clear_exact_filter_and_reload(&mut self, cx: &mut Context<Self>) {
        if self.applied_filter.exact {
            self.clear_row_search(cx);
            self.browse_page = 1;
            self.reload(cx);
        } else {
            self.reload_if_empty(cx);
        }
    }

    pub(crate) fn apply_location(&mut self, location: BrowseLocation, cx: &mut Context<Self>) {
        self.view_mode = TableViewMode::Data;
        self.browse_page = location.page;
        self.browse_page_size = location.size;
        self.structure_table = None;
        self.structure_columns.clear();
        self.structure_search
            .update(cx, |input, cx| input.set_value("", cx));
        let keyword = location.filter.keyword.clone();
        let column_opt = location
            .filter
            .column
            .as_ref()
            .map(|c| SharedString::from(format!("field:{c}")));
        self.row_search
            .update(cx, |input, cx| input.set_value(keyword, cx));
        self.field_select.update(cx, |select, cx| {
            select.set_options([], cx);
            select.set_selected(column_opt, cx);
        });
        self.applied_filter = location.filter;
        self.reload(cx);
    }

    pub(crate) fn set_view_mode(&mut self, mode: TableViewMode, cx: &mut Context<Self>) {
        if self.view_mode != mode {
            self.view_mode = mode;
            cx.emit(TableTabEvent::StatusChanged);
            cx.notify();
        }
    }

    pub(crate) fn draft_filter(&self, cx: &App) -> RowFilter {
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

    fn clear_row_search(&mut self, cx: &mut Context<Self>) {
        self.row_search.update(cx, |e, cx| e.set_value("", cx));
        self.field_select
            .update(cx, |s, cx| s.set_selected(None, cx));
        self.applied_filter = RowFilter::default();
    }

    pub(crate) fn search_rows(&mut self, clear: bool, cx: &mut Context<Self>) {
        if clear {
            self.clear_row_search(cx);
        } else {
            self.applied_filter = self.draft_filter(cx);
        }
        self.browse_page = 1;
        self.reload(cx);
    }

    pub(crate) fn copy_csv(&self, cx: &mut Context<Self>) {
        if let Some(res) = &self.browse_result {
            let csv = format_result_csv(res);
            cx.write_to_clipboard(ClipboardItem::new_string(csv));
            cx.emit(TableTabEvent::Toast(
                format!("已复制 {} 行 CSV 到剪贴板", res.rows.len()).into(),
                ToastKind::Success,
            ));
        }
    }

    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.browse_edits = None;
        self.browse_table = None;
        self.browse_result = None;
        let config = self.config.clone();
        let db = self.database.clone();
        let table = self.table.clone();
        let filter = self.applied_filter.clone();
        let page = self.browse_page;
        let page_size = self.browse_page_size;
        let link_fields = (!self.is_view).then(|| self.link_columns.clone());
        let generation = self.load.begin();
        self.error = None;
        cx.emit(TableTabEvent::StatusChanged);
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
                if !this.load.finish(generation) {
                    return;
                }
                match outcome {
                    Ok((rows, cols, edits)) => {
                        this.browse_edits = edits;
                        let browse_table = build_result_table(&rows, cx);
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
                        let structure_table = build_structure_table(&cols, cx);
                        this.subscribe_table(&browse_table, CellMenuSource::Browse, cx);
                        this.subscribe_table(&structure_table, CellMenuSource::Structure, cx);
                        this.browse_table = Some(browse_table);
                        this.browse_result = Some(rows);
                        this.structure_table = Some(structure_table);
                        filter_local_table(&this.structure_table, &this.structure_search, cx);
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
                        cx.emit(TableTabEvent::Toast(err.into(), ToastKind::Error));
                    }
                }
                cx.emit(TableTabEvent::StatusChanged);
                cx.notify();
            });
        });
        self.load.attach(generation, task);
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
                CellMenuSource::Query => return,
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
                let row_index = *row_index;
                let column_label = column_label.to_string();
                let value = value.to_string();
                let (editable, link_value, link_column, row_json) = match source {
                    CellMenuSource::Browse => {
                        let editable = (this.view_mode == TableViewMode::Data)
                            .then(|| this.browse_edits.as_ref()?.cell(row_index, &column_label))
                            .flatten();
                        let link_value = this
                            .browse_edits
                            .as_ref()
                            .and_then(|edits| edits.link_value(row_index, &column_label))
                            .map(str::to_owned);
                        let link_column = (!this.is_view).then(|| column_label.clone());
                        let row_json = this.browse_result.as_ref().and_then(|res| {
                            res.rows
                                .get(row_index)
                                .map(|row| row_to_json(&res.columns, row))
                        });
                        (editable, link_value, link_column, row_json)
                    }
                    CellMenuSource::Structure => {
                        let link_column = (!this.is_view)
                            .then(|| this.structure_columns.get(row_index).map(|c| c.name.clone()))
                            .flatten();
                        let row_json = this.structure_columns.get(row_index).map(column_to_json);
                        (None, None, link_column, row_json)
                    }
                    CellMenuSource::Query => return,
                };
                cx.emit(TableTabEvent::OpenCellMenu(CellContextMenuRequest {
                    source,
                    table: Some(this.table.clone()),
                    column_label,
                    link_column,
                    value,
                    row_json,
                    editable,
                    link_value,
                    position: *position,
                }));
            }
        });
        self._table_subscriptions.push(sub);
        if self._table_subscriptions.len() > 64 {
            let drain = self._table_subscriptions.len() - 64;
            self._table_subscriptions.drain(..drain);
        }
    }
}
