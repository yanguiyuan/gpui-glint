use crate::*;

impl Workbench {
    pub(crate) fn sync_variable_table(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let p = theme.palette();
        let environment = self.variables.editing_environment;
        let query = self.variables.search.read(cx).value().trim().to_lowercase();
        let rows = self.variables.rows[environment]
            .iter()
            .filter(|row| row.name.read(cx).value().to_lowercase().contains(&query))
            .map(|row| {
                let id = row.id;
                let name = row.name.clone();
                let expires_at = self
                    .editor_environment(environment)
                    .variables
                    .iter()
                    .find(|v| v.name == name.read(cx).value())
                    .and_then(|v| v.expires_at);
                let expiry_label = expires_at
                    .map(|expires| {
                        let time = chrono::DateTime::from_timestamp(expires, 0)
                            .map(|t| {
                                t.with_timezone(&chrono::Local)
                                    .format("%Y-%m-%d %H:%M:%S")
                                    .to_string()
                            })
                            .unwrap_or_else(|| expires.to_string());
                        if expires <= chrono::Utc::now().timestamp() {
                            format!("已过期 · {time}")
                        } else {
                            time
                        }
                    })
                    .unwrap_or_else(|| "不过期".into());
                let expiry_cell = TableCell::text(expiry_label);
                let name_cell = TableCell::custom(move || {
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .h(px(32.))
                        .font_family("Menlo")
                        .child(name.clone())
                });
                let value = row.value.clone();
                let empty = value.read(cx).value().is_empty();
                let secret = row
                    .kind
                    .read(cx)
                    .value()
                    .is_some_and(|value| value.as_ref() == "secret");
                let revealed = self.variables.revealed.contains(&(environment, id));
                let owner = cx.entity().downgrade();
                let value_cell = TableCell::custom(move || {
                    let mut cell = div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_family("Menlo");
                    if secret && !revealed {
                        cell = cell.child(
                            div()
                                .flex_1()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(if empty {
                                    "未填写"
                                } else {
                                    "••••••••••••"
                                }),
                        );
                    } else {
                        cell = cell.child(div().flex_1().min_w_0().child(value.clone()));
                    }
                    if secret {
                        let owner = owner.clone();
                        cell = cell.child(
                            IconButton::new(
                                if revealed { Icon::Shield } else { Icon::Eye },
                                "显示或隐藏变量值",
                            )
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.))
                            .flex_shrink_0()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = owner.update(cx, |this, cx| {
                                    if !this.variables.revealed.remove(&(environment, id)) {
                                        this.variables.revealed.insert((environment, id));
                                    }
                                    this.sync_variable_table(cx);
                                    cx.notify();
                                });
                            }),
                        );
                    }
                    cell
                });
                let kind = row.kind.clone();
                let type_cell = TableCell::custom(move || div().w_full().child(kind.clone()));
                let name = row.name.clone();
                let label = name.read(cx).value().to_owned();
                let open = self.variables.delete == Some((environment, id));
                let owner = cx.entity().downgrade();
                let actions = TableCell::custom(move || {
                    let copy_owner = owner.clone();
                    let name = name.clone();
                    let cancel_owner = owner.clone();
                    let confirm_owner = owner.clone();
                    let toggle_owner = owner.clone();
                    let content = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                            "删除 {}？",
                            if label.is_empty() {
                                "此变量"
                            } else {
                                &label
                            }
                        )))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("保存后，仍引用此变量的请求将无法发送。"),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("取消")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Mini)
                                        .theme(theme)
                                        .render()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = cancel_owner.update(cx, |this, cx| {
                                                this.variables.delete = None;
                                                this.sync_variable_table(cx);
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("确认删除")
                                        .kind(ButtonKind::Danger)
                                        .size(ButtonSize::Mini)
                                        .theme(theme)
                                        .render()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = confirm_owner.update(cx, |this, cx| {
                                                this.variables.rows[environment]
                                                    .retain(|row| row.id != id);
                                                this.variables.delete = None;
                                                this.sync_variable_table(cx);
                                                cx.notify();
                                            });
                                        }),
                                ),
                        );
                    let delete = Popover::new(
                        ("variable-delete-popover", id),
                        IconButton::new(Icon::Trash, "删除变量")
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.)),
                        content,
                    )
                    .theme(theme)
                    .width(260.)
                    .trigger_height(22.)
                    .open(open)
                    .on_open_change(move |open, _, cx| {
                        let _ = toggle_owner.update(cx, |this, cx| {
                            this.variables.delete = open.then_some((environment, id));
                            this.sync_variable_table(cx);
                            cx.notify();
                        });
                    });
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .child(
                            IconButton::new(Icon::Copy, "复制变量引用")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = copy_owner.update(cx, |this, cx| {
                                        let reference =
                                            format!("{{{{{}}}}}", name.read(cx).value());
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            reference.clone(),
                                        ));
                                        this.notice = format!("已复制 {reference}");
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(delete)
                });
                TableRow::new(
                    format!("environment-{environment}-{id}"),
                    [name_cell, value_cell, type_cell, expiry_cell, actions],
                )
                .focus_handle(row.name.read(cx).focus_handle(cx))
            })
            .collect::<Vec<_>>();
        self.variables.table.update(cx, |table, cx| {
            table.set_theme(theme, cx);
            table.set_rows(rows, cx);
        });
        self.sync_file_variable_table(cx);
    }
    pub(super) fn variable_scope_tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut scopes = Vec::new();
        if self.workspace.environments.len() > 1 {
            scopes.push((None, SegmentOption::new("全局变量")));
        }
        scopes.extend(self.workspace.collections.iter().map(|collection| {
            (
                Some(collection.collection.clone()),
                SegmentOption::new(format!("集合变量 · {}", collection.collection)),
            )
        }));
        let selected = scopes
            .iter()
            .position(|(scope, _)| *scope == self.variables.editing_collection)
            .unwrap_or(usize::MAX);
        let options = scopes
            .iter()
            .map(|(_, option)| option.clone())
            .collect::<Vec<_>>();
        let owner = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("variable-scope-scroll")
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        SegmentedControl::new(options)
                            .id("variable-scope-segments")
                            .selected(selected)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let Some((scope, _)) = scopes.get(index) else {
                                    return;
                                };
                                let _ = owner.update(cx, |this, cx| {
                                    if let Err(error) = this.set_variable_scope(scope.clone(), cx) {
                                        this.variables.error = Some(error);
                                    }
                                    cx.notify();
                                });
                            })
                            .render()
                            .whitespace_nowrap()
                            .flex_shrink_0(),
                    ),
            )
            .when(
                self.workspace.environments.len() > 1 && !self.workspace.collections.is_empty(),
                |tabs| {
                    tabs.child(
                        div()
                            .debug_selector(|| "variable-scope-hint".into())
                            .text_size(px(10.))
                            .text_color(rgb(self.theme.palette().text_muted))
                            .child("集合优先于全局，仅在所属集合生效"),
                    )
                },
            )
    }

    pub(crate) fn add_file_variable(&mut self, cx: &mut Context<Self>) {
        let Some(collection) = self.variables.editing_collection.as_ref().and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| &c.collection == name)
        }) else {
            return;
        };
        if self.variables.pending_file.as_ref() == Some(&collection.id) {
            return;
        }
        let mut name = "upload".to_owned();
        let mut number = 2;
        while collection.file_variables.contains_key(&name) {
            name = format!("upload_{number}");
            number += 1;
        }
        self.variables.pending_file = Some(collection.id.clone());
        self.variables
            .file_name
            .update(cx, |input, cx| input.set_value(name, cx));
        self.sync_file_variable_table(cx);
        cx.notify();
    }

    pub(super) fn sync_file_variable_table(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let owner = cx.entity().downgrade();
        let mut rows = Vec::new();
        let collection = self.variables.editing_collection.as_ref().and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| &c.collection == name)
        });
        if let Some(collection) = collection {
            let workspace_id = self.workspace.storage.workspace_id.clone();
            for (name, file) in &collection.file_variables {
                let (label, size, hash) = match file {
                    model::FileVariable::Local { path, size, sha256 } => (
                        path.to_string_lossy().into_owned(),
                        size.to_string(),
                        sha256.clone(),
                    ),
                    model::FileVariable::Unbound { .. } => {
                        ("选择本地文件".into(), "—".into(), "—".into())
                    }
                    model::FileVariable::Embedded(file) => {
                        let metadata = file.metadata().ok();
                        (
                            format!("{} · 旧版附件", file.name),
                            metadata.map_or("—".into(), |m| m.size.to_string()),
                            metadata.map_or("—".into(), |m| m.sha256.clone()),
                        )
                    }
                };
                let row_name = name.clone();
                let file = file.clone();
                let scope = (workspace_id.clone(), collection.id.clone());
                let file_owner = owner.clone();
                let icon = gpui_glint::components::ComposerReference::file(&label, false).icon();
                let value = TableCell::custom(move || {
                    let owner = file_owner.clone();
                    let scope = scope.clone();
                    let name = row_name.clone();
                    let previous = file.clone();
                    Button::new(label.clone())
                        .kind(ButtonKind::Tinted)
                        .icon(icon)
                        .size(ButtonSize::Mini)
                        .truncate_label()
                        .theme(theme)
                        .render()
                        .max_w_full()
                        .on_click(move |_, _, cx| {
                            let scope = scope.clone();
                            let name = name.clone();
                            let previous = previous.clone();
                            let _ = owner.update(cx, |_, cx| {
                                request_config_ui::choose_request_file(
                                    cx,
                                    model::FileVariable::select,
                                    move |this, result, cx| {
                                        this.update_collection_file(
                                            &scope.0,
                                            &scope.1,
                                            &name,
                                            Some(&previous),
                                            result,
                                            cx,
                                        );
                                    },
                                );
                            });
                        })
                });
                let scope = (workspace_id.clone(), collection.id.clone());
                let file = collection.file_variables[name].clone();
                let row_name = name.clone();
                let row_owner = owner.clone();
                let actions = TableCell::custom(move || {
                    let owner = row_owner.clone();
                    let scope = scope.clone();
                    let name = row_name.clone();
                    let previous = file.clone();
                    let checksum = format!("{{{{{name}.sha256}}}}");
                    div()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .child(
                            IconButton::new(Icon::Copy, "复制校验值引用")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        checksum.clone(),
                                    ))
                                }),
                        )
                        .child(
                            IconButton::new(Icon::Trash, "移除文件变量")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.update_collection_file(
                                            &scope.0,
                                            &scope.1,
                                            &name,
                                            Some(&previous),
                                            Ok(None),
                                            cx,
                                        );
                                    });
                                }),
                        )
                });
                rows.push(TableRow::new(
                    name.clone(),
                    [
                        TableCell::mono(name.clone()),
                        value,
                        TableCell::text(size),
                        TableCell::mono(hash),
                        actions,
                    ],
                ));
            }
            if self.variables.pending_file.as_ref() == Some(&collection.id) {
                let name = self.variables.file_name.clone();
                let scope = (workspace_id, collection.id.clone());
                let pick_owner = owner.clone();
                let value = TableCell::custom(move || {
                    let owner = pick_owner.clone();
                    let scope = scope.clone();
                    Button::new("选择文件")
                        .kind(ButtonKind::Tinted)
                        .icon(Icon::Upload)
                        .size(ButtonSize::Mini)
                        .theme(theme)
                        .render()
                        .on_click(move |_, _, cx| {
                            let scope = scope.clone();
                            let _ = owner.update(cx, |this, cx| {
                                let name =
                                    this.variables.file_name.read(cx).value().trim().to_owned();
                                if let Err(error) =
                                    EnvironmentVariables::default().save(None, &name, "", false)
                                {
                                    this.variables.error = Some(error);
                                    cx.notify();
                                    return;
                                }
                                request_config_ui::choose_request_file(
                                    cx,
                                    model::FileVariable::select,
                                    move |this, result, cx| {
                                        this.update_collection_file(
                                            &scope.0, &scope.1, &name, None, result, cx,
                                        );
                                    },
                                );
                            });
                        })
                });
                let actions = TableCell::custom(move || {
                    let owner = owner.clone();
                    div().flex().justify_end().child(
                        IconButton::new(Icon::Trash, "取消添加")
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.))
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.variables.pending_file = None;
                                    this.sync_file_variable_table(cx);
                                    cx.notify();
                                });
                            }),
                    )
                });
                rows.push(TableRow::new(
                    "new-file-variable",
                    [
                        TableCell::custom(move || div().w_full().child(name.clone())),
                        value,
                        TableCell::text(""),
                        TableCell::text(""),
                        actions,
                    ],
                ));
            }
        }
        self.variables.file_table.update(cx, |table, cx| {
            table.set_theme(theme, cx);
            table.set_rows(rows, cx);
        });
    }

    pub(super) fn update_collection_file(
        &mut self,
        workspace_id: &str,
        collection_id: &str,
        name: &str,
        previous_file: Option<&model::FileVariable>,
        result: Result<Option<model::FileVariable>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.storage.workspace_id != workspace_id {
            return;
        }
        let Some(collection) = self
            .workspace
            .collections
            .iter_mut()
            .find(|c| c.id == collection_id)
        else {
            return;
        };
        if collection.file_variables.get(name) != previous_file {
            self.variables.error = Some(format!("文件变量 {name} 已发生变化，请重试"));
            cx.notify();
            return;
        }
        match result {
            Ok(Some(file)) => {
                collection.file_variables.insert(name.into(), file);
            }
            Ok(None) => {
                collection.file_variables.remove(name);
            }
            Err(error) => {
                self.variables.error = Some(error);
                cx.notify();
                return;
            }
        }
        if previous_file.is_none() {
            self.variables.pending_file = None;
        }
        self.variables.error = None;
        self.workspace.storage_dirty = true;
        self.sync_file_variable_table(cx);
        self.sync_reference_inputs(cx);
        self.sync_request_preview(cx);
        self.persist(cx);
        cx.notify();
    }
}
