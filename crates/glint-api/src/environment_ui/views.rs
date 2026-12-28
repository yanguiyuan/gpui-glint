use crate::*;

impl Workbench {
    pub(crate) fn environment_proxy_binding(&self, _: &mut Context<Self>) -> gpui::Div {
        self.request_setting_row(
            "绑定代理",
            "代理在左侧代理管理中配置，可由多个环境共用；保存环境后生效。",
            div()
                .id("environment-proxy-binding")
                .debug_selector(|| "environment-proxy-binding".into())
                .child(
                    self.variables.proxy_inputs[self.variables.editing_environment]
                        .select
                        .clone(),
                ),
        )
    }
    pub(crate) fn environment_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        if self.workspace.environments.len() <= 1 && self.workspace.collections.is_empty() {
            return gpui_glint::components::EmptyState::new("暂无环境")
                .debug_selector("environment-empty")
                .theme(self.theme)
                .action(
                    Button::new("创建环境")
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "empty-create-environment".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_create_environment(window, cx)
                        })),
                )
                .render_div();
        }
        if self.variables.editing_environment == 0 && self.variables.editing_collection.is_none() {
            return gpui_glint::components::EmptyState::new(
                if self.workspace.environments.len() <= 1 {
                    "选择任意集合来管理其变量，或创建请求环境。"
                } else {
                    "请选择环境来管理全局变量；集合变量可单独设置。"
                },
            )
            .theme(self.theme)
            .render_div();
        }
        let index = self.variables.editing_environment;
        let applied = self.selected_environment(cx) == index;
        let dirty = self.environment_dirty(cx);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.variable_scope_tabs(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "{} · {}",
                                self.environment_name(index),
                                self.variables
                                    .editing_collection
                                    .as_ref()
                                    .map(|name| format!("集合 {name}"))
                                    .unwrap_or_else(|| "全局".into())
                            )),
                    )
                    .when(applied, |el| {
                        el.child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(self.theme.color(0x278258)))
                                .child("全局使用中"),
                        )
                    })
                    .when(!applied, |el| {
                        el.child(
                            Button::new("设为全局环境")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.environment.update(cx, |select, cx| {
                                        select.set_selected(Some(index.to_string().into()), cx)
                                    });
                                    this.sync_reference_inputs(cx);
                                    cx.notify();
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("变量"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(self.variables.rows[index].len().to_string()),
                    )
                    .child(
                        SearchInput::new("搜索变量名称…")
                            .control(self.variables.search.clone())
                            .width(190.)
                            .theme(self.theme)
                            .render(),
                    ),
            )
            .child(self.variables.table.clone());
        body = body
            .child(
                div()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("点击单元格编辑 · 使用 {{变量名}} 引用 · 敏感值点击眼睛后编辑"),
            )
            .when_some(self.environment_inherited_section(index, cx), |body, section| {
                body.child(section)
            })
            .when(self.variables.editing_collection.is_some(), |body| {
                body.child(div().flex().flex_col().gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("集合文件变量"))
                    .child(self.variables.file_table.clone())
                    .child(div().text_size(px(10.)).text_color(rgb(p.text_muted))
                        .child("点击文件路径可替换。大小和校验值为选择时的快照，发送时重新读取本地文件。")))
            })
            .child(
                div().flex().flex_col().gap_2()
                    .child(div().text_size(px(11.)).child("模板方法 · 点击复制引用"))
                    .child(div().flex().flex_wrap().gap_2().children(
                        super::template::METHOD_EXAMPLES.iter().map(|(expression, label)| {
                            let expression = expression.to_string();
                            Button::new(*label).kind(ButtonKind::Gray).size(ButtonSize::Mini)
                                .theme(self.theme).render()
                                .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(expression.clone())))
                        })
                    ))
                    .child(div().text_size(px(10.)).text_color(rgb(p.text_muted))
                        .child("用于 URL、参数、请求头、Cookie、认证和请求体；同次发送复用相同表达式，时间为 UTC。"))
            )
            .when(self.variables.editing_collection.is_none() && index != 0, |body| {
                body.when_some(self.environment_parent_binding(index), |body, row| {
                    body.child(row)
                })
                .child(self.environment_proxy_binding(cx))
            })
            .when_some(self.variables.error.clone(), |el, error| {
                el.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(self.theme.color(0xd34545)))
                        .child(error),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(10.))
                            .text_color(rgb(if dirty { p.accent } else { p.text_muted }))
                            .child(if dirty {
                                "有未保存的更改"
                            } else {
                                "所有更改已保存"
                            }),
                    )
                    .when(dirty, |el| {
                        el.child(
                            Button::new("放弃更改")
                                .kind(ButtonKind::Gray)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reset_environment_rows(index, cx);
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("保存更改")
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .opacity(if dirty { 1. } else { 0.45 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.environment_dirty(cx) {
                                    this.save_environment_variables(cx);
                                }
                            })),
                    ),
            );
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(p.surface))
            .child(
                div()
                    .h(px(52.))
                    .flex_shrink_0()
                    .px_5()
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("环境管理"),
                    )
                    .child(
                        Button::new("返回请求")
                            .icon(Icon::ArrowLeft)
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Mini)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.page == crate::Page::Environments {
                                    this.page = crate::Page::Requests;
                                }
                                this.variables.revealed.clear();
                                this.variables.delete = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .id("environment-table-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(24.))
                    .child(body),
            )
            .child(
                div()
                    .h(px(32.))
                    .flex_shrink_0()
                    .px_5()
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("敏感变量默认隐藏 · 已保存环境设置存储于本机 SQLite"),
            )
    }

    pub(super) fn environment_parent_binding(&self, index: usize) -> Option<gpui::Div> {
        let input = self.variables.parent_inputs.get(index)?;
        Some(self.request_setting_row(
            "父环境",
            "子环境会继承父环境的全部变量，同名变量由当前环境覆盖；保存环境后生效。",
            div()
                .id("environment-parent-binding")
                .debug_selector(|| "environment-parent-binding".into())
                .child(input.select.clone()),
        ))
    }

    pub(super) fn environment_inherited_section(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Div> {
        let inherited = self
            .workspace
            .inherited_environment_variables(index, self.variables.editing_collection.as_deref());
        if inherited.is_empty() {
            return None;
        }
        let p = self.theme.palette();
        let own_names: HashSet<String> = self.variables.rows[index]
            .iter()
            .map(|row| row.name.read(cx).value().trim().to_owned())
            .collect();
        let filter = self.variables.search.read(cx).value().to_lowercase();
        let items: Vec<_> = inherited
            .into_iter()
            .filter(|(_, var)| {
                filter.is_empty() || var.name.to_lowercase().contains(&filter)
            })
            .collect();
        let count = items.len();
        let theme = self.theme;
        Some(
            div()
                .debug_selector(|| "environment-inherited-variables".into())
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("继承自父环境的变量"),
                        )
                        .child(
                            div()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .child(count.to_string()),
                        ),
                )
                .child(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface_subtle))
                        .overflow_hidden()
                        .children(items.into_iter().enumerate().map(|(row_idx, (source, var))| {
                            let overridden = own_names.contains(&var.name);
                            let display_value = if var.secret {
                                if var.value.is_empty() {
                                    "（空）".to_owned()
                                } else {
                                    "••••••••".to_owned()
                                }
                            } else if var.value.is_empty() {
                                "（空）".to_owned()
                            } else {
                                var.value.clone()
                            };
                            let var_name = var.name.clone();
                            let var_value = if var.secret {
                                String::new()
                            } else {
                                var.value.clone()
                            };
                            let var_secret = var.secret;
                            div()
                                .px_3()
                                .py_1p5()
                                .when(row_idx > 0, |row| {
                                    row.border_t_1().border_color(rgb(p.border))
                                })
                                .flex()
                                .items_center()
                                .gap_3()
                                .text_size(px(11.))
                                .child(
                                    div()
                                        .w(px(160.))
                                        .flex_shrink_0()
                                        .font_family("Menlo")
                                        .truncate()
                                        .text_color(rgb(if overridden {
                                            p.text_muted
                                        } else {
                                            p.text
                                        }))
                                        .child(var.name.clone()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .font_family("Menlo")
                                        .truncate()
                                        .text_color(rgb(p.text_muted))
                                        .child(display_value),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.panel))
                                        .text_size(px(10.))
                                        .text_color(rgb(p.text_muted))
                                        .child(format!("来自 {source}")),
                                )
                                .child(if overridden {
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.accent_tint))
                                        .text_size(px(10.))
                                        .text_color(rgb(p.accent))
                                        .child("已覆盖")
                                        .into_any_element()
                                } else {
                                    Button::new("覆盖")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Mini)
                                        .theme(theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let row = this.variable_input(
                                                &var_name,
                                                &var_value,
                                                var_secret,
                                                cx,
                                            );
                                            this.variables.rows[index].push(row);
                                            this.sync_variable_table(cx);
                                            cx.notify();
                                        }))
                                        .into_any_element()
                                })
                        })),
                ),
        )
    }

    pub(crate) fn environment_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let applied = self.selected_environment(cx);
        let env_count = self.workspace.environments.len().saturating_sub(1);
        let mut list = div().flex().flex_col().gap_2().px_2().pb_3();
        if env_count == 0 {
            list = list.child(
                div()
                    .p_3()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("暂无环境，点击右上角 + 创建"),
            );
        }
        for (index, depth) in self.workspace.environment_tree_order() {
            let env_entry = &self.workspace.environments[index];
            let name = &env_entry.name;
            let parent_name = env_entry.variables.parent.as_deref();
            let selected = self.variables.editing_environment == index;
            let scoped = self.editor_environment(index);
            let effective = self.environment_values(index, self.variables.editing_collection.as_deref());
            let base = effective
                .0
                .get("base_url")
                .map(String::as_str)
                .unwrap_or("");
            let host = reqwest::Url::parse(base)
                .ok()
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_else(|| "未配置服务地址".into());
            let inherited_count = self
                .workspace
                .inherited_environment_variables(
                    index,
                    self.variables.editing_collection.as_deref(),
                )
                .len();
            let caption = if inherited_count > 0 {
                format!("{} 个变量 · 继承 {} 个", scoped.variables.len(), inherited_count)
            } else {
                format!("{} 个变量", scoped.variables.len())
            };
            list = list.child(
                div()
                    .id(("environment-profile", index))
                    .ml(px((depth.min(4) * 14) as f32))
                    .px_3()
                    .py_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if selected { p.accent } else { p.border }))
                    .bg(rgb(if selected { p.accent_tint } else { p.surface }))
                    .cursor_pointer()
                    .hover(move |s| {
                        if selected {
                            s
                        } else {
                            s.bg(rgb(p.surface_subtle))
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                if index == 2 {
                                    Icon::Code.render(14.)
                                } else {
                                    Icon::Globe.render(14.)
                                }
                                .text_color(rgb(if selected { p.accent } else { p.text_muted }))
                                .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.clone()),
                            )
                            .when(index == applied, |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(rgb(p.accent_tint))
                                        .text_size(px(10.))
                                        .text_color(rgb(p.accent))
                                        .child("使用中"),
                                )
                            }),
                    )
                    .when_some(parent_name, |card, parent| {
                        card.child(
                            div()
                                .mt_1()
                                .text_size(px(10.))
                                .text_color(rgb(p.text_muted))
                                .truncate()
                                .child(format!("继承自 {parent}")),
                        )
                    })
                    .child(
                        div()
                            .mt_1p5()
                            .font_family("Menlo")
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .truncate()
                            .child(host),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(caption),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.variables.editing_environment = index;
                        this.variables.revealed.clear();
                        this.variables.delete = None;
                        this.variables.error = None;
                        this.variables
                            .search
                            .update(cx, |entry, cx| entry.set_value("", cx));
                        cx.notify();
                    })),
            );
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.panel))
            .child(
                div()
                    .h(px(44.))
                    .flex_shrink_0()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("请求环境"))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("{env_count}")),
                    )
                    .child(div().flex_1())
                    .when(
                        self.workspace.environments.len() > 1
                            || !self.workspace.collections.is_empty(),
                        |header| {
                            header.child(
                                IconButton::new(Icon::Plus, "创建环境")
                                    .theme(self.theme)
                                    .render()
                                    .debug_selector(|| "sidebar-create-environment".into())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.begin_create_environment(window, cx);
                                    })),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("environment-list-scroll")
                    .overflow_y_scroll()
                    .child(list),
            )
    }
}
