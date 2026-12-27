use super::*;

impl DbWorkspace {
    pub(super) fn active_config(&self) -> Option<&ConnectionConfig> {
        let id = self.active_connection?;
        self.connections.iter().find(|c| c.id == id)
    }

    pub(super) fn sync_connection_select(&self, cx: &mut Context<Self>) {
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

    pub(super) fn persist(&self) {
        let _ = self.save_workspace();
    }

    pub(super) fn save_workspace(&self) -> Result<(), String> {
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

    pub(super) fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        self._test_task = None;
        cx.notify();
    }

    pub(super) fn parse_dialog_dsn(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn test_dialog_connection(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn save_dialog_connection(&mut self, cx: &mut Context<Self>) {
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

}
