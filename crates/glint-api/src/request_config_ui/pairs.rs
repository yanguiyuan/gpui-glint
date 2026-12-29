use super::*;

impl RequestConfigView {
    pub(crate) fn pair(
        &mut self,
        pair: &Pair,
        resolver: Option<&TextReferenceResolver>,
        cx: &mut Context<Self>,
    ) -> PairInput {
        let entry = |value: &str, placeholder: &str, cx: &mut Context<Self>| {
            cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
        };
        let key = entry(&pair.key, "键", cx);
        let value = entry(&pair.value, "值", cx);
        let note = entry(&pair.note, "说明", cx);
        let expires_in = entry(&pair.expires_in, "留空表示不过期，例如 $.expires_in", cx);
        for entry in [&key, &value, &note, &expires_in] {
            let mut previous = entry.read(cx).value().to_string();
            self.row_subscriptions
                .push(cx.observe(entry, move |_, entry, cx| {
                    let current = entry.read(cx).value().to_string();
                    if current != previous {
                        previous = current;
                        cx.emit(RequestConfigEvent::SyncReferenceInputs);
                    }
                    cx.notify();
                }));
        }
        if let Some(resolver) = resolver {
            for entry in [&key, &value] {
                entry.update(cx, |entry, cx| {
                    entry.set_reference_resolver(Some(resolver.clone()), cx)
                });
            }
        }
        PairInput {
            enabled: pair.enabled,
            key,
            value,
            note,
            expires_in,
        }
    }

    pub(crate) fn extractor_input(&mut self, pair: &Pair, cx: &mut Context<Self>) -> PairInput {
        let input = self.pair(pair, None, cx);
        input
            .key
            .update(cx, |entry, cx| entry.set_placeholder("变量名", cx));
        input.value.update(cx, |entry, cx| {
            entry.set_placeholder("JSONPath，例如 $.data.token", cx);
            entry.set_reference_resolver(None, cx);
        });
        input
    }

    pub(crate) fn pair_rows_mut(&mut self, kind: usize) -> &mut Vec<PairInput> {
        match kind {
            1 => &mut self.headers,
            2 => &mut self.cookies,
            3 => &mut self.extractors,
            4 => &mut self.form,
            5 => &mut self.trigger_rows,
            _ => &mut self.params,
        }
    }

    pub(crate) fn sync_pair_tables(
        &mut self,
        pair_ctx: PairTableContext,
        cx: &mut Context<Self>,
    ) {
        self.pair_ctx = pair_ctx;
        self.rebuild_pair_tables(cx);
    }

    pub(crate) fn rebuild_pair_tables(&mut self, cx: &mut Context<Self>) {
        if let Some((kind, id)) = self.pair_delete {
            if !self
                .pair_rows_mut(kind)
                .iter()
                .any(|row| row.key.entity_id() == id)
            {
                self.pair_delete = None;
            }
        }
        let response_json = self.pair_ctx.response_json.clone();
        let secret_names = self.pair_ctx.secret_names.clone();
        let trigger_options = self.pair_ctx.trigger_options.clone();
        self.table_subscriptions.clear();
        self.extractor_cells.clear();
        let theme = gpui_glint::theme::active_theme(cx);
        for kind in [0, 1, 2, 3, 4, 5] {
            let mut new_extractor_cells = Vec::new();
            let rows = match kind {
                1 => &self.headers,
                2 => &self.cookies,
                3 => &self.extractors,
                4 => &self.form,
                5 => &self.trigger_rows,
                _ => &self.params,
            };
            let rows: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(i, row)| {
                    let owner = cx.entity().downgrade();
                    let enabled = row.enabled;
                    let check = TableCell::custom(move || {
                        let owner = owner.clone();
                        Checkbox::new("")
                            .theme(theme)
                            .checked(enabled)
                            .on_change(move |checked, _, cx| {
                                cx.stop_propagation();
                                let _ = owner.update(cx, |this, cx| {
                                    this.pair_rows_mut(kind)[i].enabled = checked;
                                    this.rebuild_pair_tables(cx);
                                    cx.emit(RequestConfigEvent::SyncReferenceInputs);
                                    cx.notify();
                                });
                            })
                            .render()
                    });
                    let key = row.key.clone();
                    let value = row.value.clone();
                    let note = if kind == 3 {
                        row.expires_in.clone()
                    } else {
                        row.note.clone()
                    };
                    let target_select = if kind == 5 {
                        let options: Vec<_> = trigger_options
                            .iter()
                            .map(|(id, label)| SelectOption::new(id.clone(), label.clone()))
                            .collect();
                        let selected = row.value.read(cx).value().to_owned();
                        let select = cx.new(|cx| Select::new(options, cx).selected(selected));
                        let target = row.value.clone();
                        self.table_subscriptions.push(cx.subscribe(
                            &select,
                            move |_: &mut Self, select, event: &SelectEvent, cx| {
                                let SelectEvent::Changed(value) = event;
                                select.update(cx, |select, cx| {
                                    select.set_selected(Some(value.clone()), cx)
                                });
                                target
                                    .update(cx, |entry, cx| entry.set_value(value.to_string(), cx));
                            },
                        ));
                        Some(select)
                    } else {
                        None
                    };
                    let extractor_cell = (kind == 3).then(|| {
                        let cell = cx.new(|cx| {
                            json_picker_ui::ExtractorCell::new(
                                i,
                                row.key.clone(),
                                row.value.clone(),
                                response_json.clone(),
                                secret_names.clone(),
                                cx,
                            )
                        });
                        new_extractor_cells.push(cell.clone());
                        cell
                    });
                    let owner = cx.entity().downgrade();
                    let row_id = row.key.entity_id();
                    let open = self.pair_delete == Some((kind, row_id));
                    let label = row.key.read(cx).value().to_owned();
                    let delete = TableCell::custom(move || {
                        let toggle_owner = owner.clone();
                        let confirm_owner = owner.clone();
                        pair_ui::delete_popover(
                            format!("pair-delete-{kind}-{i}"),
                            label.clone(),
                            open,
                            theme,
                            move |open, _, cx| {
                                let _ = toggle_owner.update(cx, |this, cx| {
                                    this.pair_delete = open.then_some((kind, row_id));
                                    cx.emit(RequestConfigEvent::FocusRoot);
                                    this.rebuild_pair_tables(cx);
                                    cx.notify();
                                });
                            },
                            move |_, _, cx| {
                                let _ = confirm_owner.update(cx, |this, cx| {
                                    if this.pair_delete != Some((kind, row_id)) {
                                        return;
                                    }
                                    let rows = this.pair_rows_mut(kind);
                                    if let Some(index) =
                                        rows.iter().position(|row| row.key.entity_id() == row_id)
                                    {
                                        rows.remove(index);
                                    }
                                    this.pair_delete = None;
                                    if kind == 3 {
                                        cx.emit(RequestConfigEvent::CancelJsonPick);
                                    }
                                    this.rebuild_pair_tables(cx);
                                    cx.emit(RequestConfigEvent::SyncReferenceInputs);
                                    cx.notify();
                                });
                            },
                        )
                    });
                    let mut cells = vec![
                        check,
                        TableCell::custom(move || {
                            div()
                                .w_full()
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .font_family("Menlo")
                                .child(key.clone())
                        }),
                        TableCell::custom(move || {
                            if let Some(select) = &target_select {
                                return select.clone().into_any_element();
                            }
                            if let Some(cell) = &extractor_cell {
                                return cell.clone().into_any_element();
                            }
                            div()
                                .w_full()
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .font_family("Menlo")
                                .child(value.clone())
                                .into_any_element()
                        }),
                        TableCell::custom(move || {
                            div()
                                .w_full()
                                .h(px(26.))
                                .flex()
                                .items_center()
                                .child(note.clone())
                        }),
                        delete,
                    ];
                    if kind == 5 {
                        cells.remove(3);
                        cells.insert(1, TableCell::text("变量缺失或过期"));
                        cells.insert(3, TableCell::text("执行集合请求"));
                    }
                    TableRow::new(i.to_string(), cells)
                        .focus_handle(row.key.read(cx).focus_handle(cx))
                })
                .collect();
            let table = match kind {
                1 => &self.headers_table,
                2 => &self.cookies_table,
                3 => &self.extractors_table,
                4 => &self.form_table,
                5 => &self.triggers_table,
                _ => &self.params_table,
            };
            table.update(cx, |table, cx| {
                table.set_rows(rows, cx);
            });
            for cell in new_extractor_cells {
                let sub = cx.subscribe(
                    &cell,
                    |_: &mut Self, _, event: &json_picker_ui::ExtractorCellEvent, cx| {
                        let json_picker_ui::ExtractorCellEvent::PickJsonPath(row) = event;
                        cx.emit(RequestConfigEvent::StartJsonPick(*row));
                    },
                );
                self.table_subscriptions.push(sub);
                self.extractor_cells.push(cell);
            }
        }
    }

    pub(super) fn render_pair_table(&self, headers: bool, cx: &App) -> gpui::Div {
        let p = gpui_glint::theme::active_theme(cx).palette();
        let table = div().child(if headers {
            self.headers_table.clone()
        } else {
            self.params_table.clone()
        });
        table.child(
            div()
                .flex()
                .items_center()
                .pt_3()
                .text_size(px(10.))
                .text_color(rgb(p.text_muted))
                .child(if headers {
                    "Authorization 由身份验证配置生成。"
                } else {
                    "发送时仅包含已勾选的参数。"
                }),
        )
    }
}
