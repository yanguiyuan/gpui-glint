use super::*;

impl DbWorkspace {
    pub(super) fn invalidate_browse_edits(&mut self) {
        self.browse_edits = None;
        self.cell_menu = None;
        self.close_cell_editor();
    }

    pub(super) fn close_cell_editor(&mut self) {
        if self
            .cell_editor
            .as_ref()
            .is_some_and(|editor| !editor.saving)
        {
            self.cell_editor = None;
        }
    }

    pub(super) fn editable_cell(&self, menu: &CellMenuState) -> Option<CellUpdate> {
        if menu.source != CellMenuSource::Browse || self.tab != WorkspaceTab::Browse {
            return None;
        }
        self.browse_edits
            .as_ref()?
            .cell(menu.row_index, &menu.column_label)
    }

    pub(super) fn open_cell_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn save_cell(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn render_cell_editor(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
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

    pub(super) fn copy_cell_value(&mut self, value: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(value));
        self.cell_menu = None;
        self.push_toast("已复制单元格值", ToastKind::Success, cx);
        cx.notify();
    }

    pub(super) fn copy_row_json(&mut self, source: CellMenuSource, row_index: usize, cx: &mut Context<Self>) {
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

    pub(super) fn open_cell_detail(&mut self, title: String, value: String, cx: &mut Context<Self>) {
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

    pub(super) fn display_text_width(text: &str, char_px: f32) -> f32 {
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

    pub(super) fn compute_column_layout(result: &QueryResult) -> Vec<(f32, bool)> {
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

    pub(super) fn format_csv_cell(cell: &str) -> String {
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

    pub(super) fn copy_result_csv(&mut self, source: CellMenuSource, cx: &mut Context<Self>) {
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

    pub(super) fn build_result_table(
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

    pub(super) fn build_structure_table(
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

}
