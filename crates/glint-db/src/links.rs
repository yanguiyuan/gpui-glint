use super::*;

pub(super) struct BrowseLocation {
    table: String,
    filter: RowFilter,
    page: usize,
    size: usize,
}

impl Field {
    fn label(&self) -> String {
        format!("{}.{}", self.table, self.column)
    }
}

impl DbWorkspace {
    fn current_links(&self) -> impl Iterator<Item = &FieldLink> {
        self.links.iter().filter(|link| {
            Some(link.connection) == self.active_connection
                && link.database == self.selected_database
        })
    }

    fn directions(&self) -> impl Iterator<Item = (&Field, &Field)> {
        self.current_links()
            .flat_map(|link| [(&link.left, &link.right), (&link.right, &link.left)])
    }

    pub(super) fn link_fields(&self, table: &str) -> Vec<String> {
        self.directions()
            .filter(|(from, _)| from.table == table)
            .map(|(from, _)| from.column.clone())
            .collect()
    }

    fn toggle_link(&mut self, from: Field, to: Field, cx: &mut Context<Self>) {
        self.cell_menu = None;
        self.link_start = None;
        let Some(connection) = self.active_connection else {
            return;
        };
        if from == to {
            cx.notify();
            return;
        }
        let left_table = from.table.clone();
        let right_table = to.table.clone();
        let old = self.links.clone();
        self.links.retain(|link| {
            !(link.connection == connection
                && link.database == self.selected_database
                && ((link.left == from && link.right == to)
                    || (link.right == from && link.left == to)))
        });
        let added = old.len() == self.links.len();
        if added {
            self.links.push(FieldLink {
                connection,
                database: self.selected_database.clone(),
                left: from,
                right: to,
            });
        }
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
            // Invalidate cached rows/edits in parked tabs affected by the changed link so
            // switching back reloads their link metadata while keeping filter/page state.
            for open in &mut self.open_tabs {
                if self.active_tab_id == Some(open.id) {
                    continue;
                }
                if let OpenDbTabKind::Table(state) = &mut open.kind
                    && (state.table == left_table || state.table == right_table)
                {
                    state.browse_result = None;
                    state.browse_edits = None;
                    state.browse_table = None;
                }
            }
            if added {
                self.reload_active_table(cx);
            }
        }
        cx.notify();
    }

    fn navigate(&mut self, location: BrowseLocation, cx: &mut Context<Self>) {
        self.ensure_table_tab_active(location.table, cx);
        self.tab = WorkspaceTab::Browse;
        self.browse_page = location.page;
        self.browse_page_size = location.size;
        self.structure_table = None;
        self.structure_columns.clear();
        self.structure_search
            .update(cx, |input, cx| input.set_value("", cx));
        self.row_search.update(cx, |input, cx| {
            input.set_value(location.filter.keyword.clone(), cx)
        });
        self.field_select.update(cx, |select, cx| {
            select.set_options([], cx);
            select.set_selected(
                location
                    .filter
                    .column
                    .as_ref()
                    .map(|c| format!("field:{c}").into()),
                cx,
            );
        });
        self.applied_filter = location.filter;
        self.reload_active_table(cx);
    }

    fn follow_link(&mut self, target: Field, cx: &mut Context<Self>) {
        let Some(menu) = self.cell_menu.take() else {
            return;
        };
        let Some(table) = self.selected_table.clone() else {
            return;
        };
        let Some(value) = self
            .browse_edits
            .as_ref()
            .and_then(|rows| rows.link_value(menu.row_index, &menu.column_label))
            .map(str::to_owned)
        else {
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
        self.browse_history.push(BrowseLocation {
            table,
            filter: self.applied_filter.clone(),
            page: self.browse_page,
            size: self.browse_page_size,
        });
        self.navigate(
            BrowseLocation {
                table: target.table,
                filter: RowFilter {
                    keyword: value,
                    column: Some(target.column),
                    exact: true,
                },
                page: 1,
                size: self.browse_page_size,
            },
            cx,
        );
    }

    pub(super) fn link_header(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let theme = self.theme(cx);
        if self.tab == WorkspaceTab::Query {
            return None;
        }
        let header = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_2()
            .text_size(px(12.))
            .text_color(rgb(theme.palette().text_muted));
        let label = div().flex_1().min_w_0().truncate();
        if let Some(start) = &self.link_start {
            return Some(
                header
                    .child(
                        Button::new("取消关联设置")
                            .theme(theme)
                            .size(ButtonSize::Small)
                            .render()
                            .flex_shrink_0()
                            .debug_selector(|| "db-link-cancel".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.link_start = None;
                                cx.notify();
                            })),
                    )
                    .child(label.child(format!("右键选择目标字段  ·  {}", start.label()))),
            );
        }
        let prev = self.browse_history.last()?;
        let status = if self.applied_filter.exact {
            "精确匹配  ·  "
        } else {
            ""
        };
        Some(
            header
                .child(
                    Button::new("返回")
                        .theme(theme)
                        .size(ButtonSize::Small)
                        .render()
                        .flex_shrink_0()
                        .debug_selector(|| "db-link-back".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(prev) = this.browse_history.pop() {
                                this.navigate(prev, cx);
                            }
                        })),
                )
                .child(label.child(format!("{status}来自 {}", prev.table))),
        )
    }

    pub(super) fn link_menu(
        &self,
        menu: &CellMenuState,
        cx: &mut Context<Self>,
    ) -> Vec<gpui::AnyElement> {
        let mut items = Vec::new();
        let Some(table) = self.selected_table.as_ref() else {
            return items;
        };
        if !self.tables.iter().any(|t| &t.name == table && !t.is_view) {
            return items;
        }
        let column = match menu.source {
            CellMenuSource::Browse => menu.column_label.clone(),
            CellMenuSource::Structure => {
                let Some(c) = self.structure_columns.get(menu.row_index) else {
                    return items;
                };
                c.name.clone()
            }
            CellMenuSource::Query => return items,
        };
        let field = Field {
            table: table.clone(),
            column,
        };
        let theme = self.theme(cx);
        let p = theme.palette();
        let item = |id: &'static str, index: usize, label: String| {
            div()
                .id((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .px_2p5()
                .py_1p5()
                .rounded(px(5.))
                .cursor_pointer()
                .truncate()
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .child(label)
        };
        let targets: Vec<_> = self
            .directions()
            .filter(|(from, _)| **from == field)
            .map(|(_, to)| to.clone())
            .collect();
        for (index, target) in targets.iter().cloned().enumerate() {
            if menu.source == CellMenuSource::Browse {
                items.push(
                    item("db-jump", index, format!("跳转到  {}", target.label()))
                        .text_color(rgb(p.accent))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.follow_link(target.clone(), cx)),
                        )
                        .into_any_element(),
                );
            }
        }
        if let Some(start) = self.link_start.clone() {
            if start != field && !targets.contains(&start) {
                let to = field.clone();
                items.push(
                    item("db-link-end", 0, format!("与 {} 建立关联", start.label()))
                        .text_color(rgb(p.accent))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_link(start.clone(), to.clone(), cx)
                        }))
                        .into_any_element(),
                );
            }
        } else {
            let from = field.clone();
            items.push(
                item("db-link-start", 0, format!("建立关联  ·  {}", from.column))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cell_menu = None;
                        this.link_start = Some(from.clone());
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        for (index, to) in targets.into_iter().enumerate() {
            let from = field.clone();
            items.push(
                item("db-unlink", index, format!("解除关联  ·  {}", to.label()))
                    .text_color(rgb(p.text_muted))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_link(from.clone(), to.clone(), cx)
                    }))
                    .into_any_element(),
            );
        }
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn linked_records_round_trip(cx: &mut gpui::TestAppContext) {
        cx.executor().allow_parking();
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("links.sqlite");
        let path = dir.path().join("connections.json");
        let cfg = ConnectionConfig::sqlite("test", file.to_str().unwrap());
        rusqlite::Connection::open(file).unwrap().execute_batch("
            CREATE TABLE resources(resource_id INTEGER PRIMARY KEY);
            CREATE TABLE collection_resources(resource_id INTEGER, collection_id INTEGER, PRIMARY KEY(resource_id,collection_id));
            CREATE TABLE collections(collection_id INTEGER PRIMARY KEY, title TEXT);
            INSERT INTO resources VALUES (4193),(74193);
            INSERT INTO collection_resources VALUES (4193,7),(4193,8),(74193,17);
            INSERT INTO collections VALUES (7,'seven'),(8,'eight'),(17,'seventeen');
        ").unwrap();
        storage::save(
            &path,
            &storage::SavedWorkspace {
                active_connection: Some(cfg.id),
                connections: vec![cfg],
                ..Default::default()
            },
        )
        .unwrap();
        let (ws, win) =
            cx.add_window_view(|_, cx| DbWorkspace::new_with_storage(path.clone(), None, cx));
        let wait = |win: &mut gpui::VisualTestContext| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                win.run_until_parked();
                if ws.read_with(win, |w, _| !w.loading) {
                    break;
                }
                assert!(std::time::Instant::now() < deadline);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            ws.read_with(win, |w, _| assert!(w.error.is_none(), "{:?}", w.error));
        };
        let select = |win: &mut gpui::VisualTestContext, table: &str| {
            ws.update(win, |w, cx| w.select_table(table.into(), cx));
            wait(win);
        };
        let action = |win: &mut gpui::VisualTestContext, column: usize, item: &'static str| {
            let header = win
                .debug_bounds(["table-header-cell-0", "table-header-cell-1"][column])
                .unwrap();
            win.simulate_mouse_down(
                gpui::point(header.center().x, header.bottom() + px(8.)),
                MouseButton::Right,
                Default::default(),
            );
            let button = win
                .debug_bounds(item)
                .unwrap_or_else(|| panic!("missing {item}"));
            win.simulate_click(button.center(), Default::default());
            wait(win);
        };
        wait(win);
        select(win, "resources");
        action(win, 0, "db-link-start-0");
        let cancel = win.debug_bounds("db-link-cancel").unwrap();
        let grid = win.debug_bounds("data-table").unwrap();
        assert!(cancel.bottom() <= grid.top() + px(1.));
        select(win, "collection_resources");
        action(win, 0, "db-link-end-0");
        action(win, 1, "db-link-start-0");
        select(win, "collections");
        action(win, 0, "db-link-end-0");
        assert_eq!(storage::load(&path).links.len(), 2);
        select(win, "resources");
        action(win, 0, "db-jump-0");
        ws.read_with(win, |w, _| {
            assert_eq!(w.browse_result.as_ref().unwrap().total_rows, Some(2));
            assert!(
                w.browse_edits
                    .as_ref()
                    .unwrap()
                    .cell(0, "collection_id")
                    .is_none()
            );
        });
        action(win, 1, "db-jump-0");
        ws.read_with(win, |w, _| {
            assert_eq!(w.browse_result.as_ref().unwrap().rows, [["7", "seven"]])
        });
        win.simulate_resize(gpui::size(px(720.), px(540.)));
        win.run_until_parked();
        let back = win.debug_bounds("db-link-back").unwrap();
        let grid = win.debug_bounds("data-table").unwrap();
        assert!(back.left() >= px(0.) && back.right() <= px(720.));
        assert!(back.bottom() <= grid.top() + px(1.));
        win.simulate_click(back.center(), Default::default());
        wait(win);
        ws.read_with(win, |w, _| {
            assert_eq!(w.browse_result.as_ref().unwrap().total_rows, Some(2))
        });
        action(win, 0, "db-jump-0");
        ws.read_with(win, |w, _| {
            assert_eq!(w.browse_result.as_ref().unwrap().rows, [["4193"]])
        });
        action(win, 0, "db-unlink-0");
        assert_eq!(storage::load(&path).links.len(), 1);
    }
}
