use super::*;

impl DbWorkspace {
    pub(super) fn filter_local(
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

    pub(super) fn clear_row_search(&mut self, cx: &mut Context<Self>) {
        self.row_search.update(cx, |e, cx| e.set_value("", cx));
        self.field_select
            .update(cx, |s, cx| s.set_selected(None, cx));
        self.applied_filter = RowFilter::default();
    }

    pub(super) fn draft_filter(&self, cx: &Context<Self>) -> RowFilter {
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

    pub(super) fn search_rows(&mut self, clear: bool, cx: &mut Context<Self>) {
        if clear {
            self.clear_row_search(cx);
        } else {
            self.applied_filter = self.draft_filter(cx);
        }
        self.browse_page = 1;
        self.reload_active_table(cx);
    }

    pub(super) fn reset_active_table_fields(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn park_active_tab(&mut self, cx: &Context<Self>) {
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

    pub(super) fn restore_tab(&mut self, id: u64, cx: &mut Context<Self>) {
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

    pub(super) fn ensure_table_tab_active(&mut self, table: String, cx: &mut Context<Self>) {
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

    pub(super) fn subscribe_table(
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

}
