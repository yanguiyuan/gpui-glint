use super::super::*;

impl Workbench {
    fn import_hosts_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let result = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .ok_or_else(|| "剪贴板中没有文本，请先复制 Hosts 配置".to_owned())
            .and_then(|text| environment::HostMapping::parse_hosts(&text));
        match result {
            Ok(mappings) => {
                let index = self.proxy.editing;
                let mut added = 0;
                let mut updated = 0;
                for mapping in mappings {
                    if let Some(row) =
                        self.proxy.profile_inputs[index]
                            .mappings
                            .iter()
                            .find(|row| {
                                row.name
                                    .read(cx)
                                    .value()
                                    .trim()
                                    .trim_end_matches('.')
                                    .eq_ignore_ascii_case(&mapping.domain)
                            })
                    {
                        row.name
                            .update(cx, |entry, cx| entry.set_value(mapping.domain, cx));
                        row.value
                            .update(cx, |entry, cx| entry.set_value(mapping.ip, cx));
                        updated += 1;
                    } else {
                        let row = self.mapping_input(&mapping.domain, &mapping.ip, cx);
                        self.proxy.profile_inputs[index].mappings.push(row);
                        added += 1;
                    }
                }
                // Replace empty placeholders left by the Add mapping button.
                self.proxy.profile_inputs[index].mappings.retain(|row| {
                    !row.name.read(cx).value().trim().is_empty()
                        || !row.value.read(cx).value().trim().is_empty()
                });
                self.sync_proxy_table(index, cx);
                self.variables.error = None;
                self.notice =
                    format!("已导入 Hosts：新增 {added} 条，更新 {updated} 条；保存代理后生效");
            }
            Err(error) => self.variables.error = Some(error),
        }
        cx.notify();
    }
    fn export_hosts(&mut self, cx: &mut Context<Self>) {
        let mappings = self.proxy.profile_inputs[self.proxy.editing]
            .mappings
            .iter()
            .map(|row| row.draft(cx));
        let text = match environment::HostMapping::format_hosts(mappings) {
            Ok(text) => text,
            Err(error) => {
                self.variables.error = Some(error);
                cx.notify();
                return;
            }
        };
        let directory = gpui_glint::paths::home_dir().unwrap_or_default();
        let picker = cx.prompt_for_new_path(&directory, Some("hosts"));
        cx.spawn(async move |this, cx| {
            let result = async {
                let path = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = path else { return Ok(None) };
                let output = path.clone();
                cx.background_executor()
                    .spawn(async move { std::fs::write(output, text) })
                    .await
                    .map_err(|e| e.to_string())?;
                Ok::<_, String>(Some(path))
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(Some(path)) => {
                        this.variables.error = None;
                        this.notice =
                            format!("Hosts 已导出至 {}", gpui_glint::paths::display_path(&path));
                        this.toasts.update(cx, |host, cx| {
                            host.push(Toast::new("Hosts 导出成功").kind(ToastKind::Success), cx)
                        });
                    }
                    Ok(None) => return,
                    Err(error) => this.variables.error = Some(format!("导出 Hosts 失败：{error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn proxy_hosts_menu(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let index = self.proxy.editing;
        let owner = cx.entity().downgrade();
        let content = div()
            .flex()
            .flex_col()
            .child(
                MenuItem::new("proxy-hosts-import-item", "从剪贴板导入")
                    .icon(Icon::Upload)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "proxy-hosts-import".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.proxy.profile_inputs[index].hosts_menu_open = false;
                        this.import_hosts_from_clipboard(cx);
                    })),
            )
            .child(
                MenuItem::new("proxy-hosts-export-item", "导出 Hosts 文件…")
                    .icon(Icon::Download)
                    .theme(self.theme)
                    .render()
                    .debug_selector(|| "proxy-hosts-export".into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.proxy.profile_inputs[index].hosts_menu_open = false;
                        this.export_hosts(cx);
                        cx.notify();
                    })),
            );
        DropdownMenu::new(
            "proxy-hosts-menu",
            Button::new("Hosts")
                .disclosure(self.proxy.profile_inputs[index].hosts_menu_open)
                .kind(ButtonKind::Plain)
                .size(ButtonSize::Mini)
                .theme(self.theme)
                .render()
                .debug_selector(|| "proxy-hosts-menu".into()),
            content,
        )
        .theme(self.theme)
        .open(self.proxy.profile_inputs[index].hosts_menu_open)
        .on_open_change(move |open, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                if let Some(input) = this.proxy.profile_inputs.get_mut(index) {
                    input.hosts_menu_open = open;
                    cx.notify();
                }
            });
        })
        .render()
    }


    pub(super) fn proxy_delete_popover(&self, cx: &mut Context<Self>) -> Popover {
        let index = self.proxy.editing;
        let id = self.workspace.proxies[index].id.clone();
        let confirm_id = id.clone();
        let theme = self.theme;
        let owner = cx.entity().downgrade();
        gpui_glint::components::ConfirmPopover::new(
            "proxy-delete-popover",
            Button::new("删除代理")
                .kind(ButtonKind::DangerTinted)
                .size(ButtonSize::Small)
                .theme(theme)
                .render()
                .debug_selector(|| "proxy-delete".into()),
            format!("删除代理“{}”？", self.workspace.proxies[index].name),
        )
        .description("删除后，所有绑定此代理的环境将解除绑定。")
        .cancel_kind(ButtonKind::Gray)
        .cancel_debug_selector("proxy-delete-cancel")
        .confirm_debug_selector("proxy-delete-confirm")
        .theme(theme)
        .width(280.)
        .padding(12.)
        .trigger_height(28.)
        .above_trigger()
        .open(self.proxy.profile_inputs[index].delete_profile)
        .on_open_change(move |open, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                if let Some(index) = this.workspace.proxies.iter().position(|p| p.id == id) {
                    this.proxy.profile_inputs[index].delete_profile = open;
                    cx.notify();
                }
            });
        })
        .on_confirm(cx.listener(move |this, _, _, cx| {
            if let Some(index) = this
                .workspace
                .proxies
                .iter()
                .position(|p| p.id == confirm_id)
            {
                if this.proxy.profile_inputs[index].delete_profile {
                    this.proxy.editing = index;
                    this.delete_proxy_profile(cx);
                }
            }
        }))
        .into_popover()
    }
    pub(crate) fn proxy_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        let mut list = div()
            .id("proxy-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .pt_2()
            .pb_3()
            .flex()
            .flex_col()
            .gap_2();
        if self.workspace.proxies.is_empty() {
            list = list.child(
                div()
                    .p_3()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child("暂无代理，点击右上角 + 新建"),
            );
        }
        for (index, profile) in self.workspace.proxies.iter().enumerate() {
            let selected = index == self.proxy.editing;
            let input = self.proxy.profile_inputs.get(index);
            let enabled = input.map_or(profile.settings.enabled, |i| i.enabled);
            let built_in = input.map_or(profile.settings.built_in, |i| i.built_in);
            let running = self.proxy.services.get(&profile.id);
            let item_dirty = self
                .proxy
                .profile_names
                .get(index)
                .is_some_and(|e| e.read(cx).value().trim() != profile.name)
                || (input.is_some()
                    && self.profile_draft(index, cx).as_ref().ok() != Some(&profile.settings));
            let port_text = input
                .map(|i| i.listener_port.read(cx).value().trim().to_owned())
                .unwrap_or_else(|| profile.settings.listener.port.to_string());
            let endpoint = if let Some(service) = running {
                format!("监听中 · {}", service.address)
            } else if built_in {
                if port_text.is_empty() || port_text == "0" {
                    "内置代理 · 自动端口".to_owned()
                } else {
                    format!("内置代理 · 端口 {port_text}")
                }
            } else {
                let url = input
                    .map(|i| i.url.read(cx).value().trim().to_owned())
                    .unwrap_or_else(|| profile.settings.url.clone());
                if url.is_empty() {
                    "未配置代理地址".to_owned()
                } else {
                    url
                }
            };
            let mapping_count = input.map_or(profile.settings.mappings.len(), |i| i.mappings.len());
            let bound_count = self
                .workspace
                .environments
                .iter()
                .filter(|env| env.variables.proxy_id.as_ref() == Some(&profile.id))
                .count();
            list = list.child(
                div()
                    .id(("proxy-profile", index))
                    .px_3()
                    .py_2p5()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(if selected { p.accent_tint } else { p.border }))
                    .bg(rgb(if selected { p.accent_tint } else { p.surface }))
                    .cursor_pointer()
                    .hover(move |style| {
                        if selected {
                            style
                        } else {
                            style.bg(rgb(p.surface_subtle))
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::Shuffle
                                    .render(14.)
                                    .text_color(rgb(if selected { p.accent } else { p.text_muted }))
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(profile.name.clone()),
                            )
                            .when(item_dirty, |row| {
                                row.child(
                                    div()
                                        .size(px(6.))
                                        .rounded_full()
                                        .flex_shrink_0()
                                        .bg(rgb(p.accent)),
                                )
                            })
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(rgb(if enabled {
                                        p.green_tint
                                    } else {
                                        p.surface_subtle
                                    }))
                                    .text_size(px(10.))
                                    .text_color(rgb(if enabled {
                                        self.theme.color(0x16833a)
                                    } else {
                                        p.text_muted
                                    }))
                                    .child(
                                        div()
                                            .size(px(5.))
                                            .rounded_full()
                                            .bg(rgb(if enabled { 0x22c55e } else { p.text_muted }))
                                            .when(!enabled, |d| d.opacity(0.45)),
                                    )
                                    .child(if enabled { "已启用" } else { "已停用" }),
                            ),
                    )
                    .child(
                        div()
                            .mt_1p5()
                            .font_family("Menlo")
                            .text_size(px(10.))
                            .text_color(rgb(if running.is_some() {
                                self.theme.color(0x16833a)
                            } else {
                                p.text_muted
                            }))
                            .truncate()
                            .child(endpoint),
                    )
                    .child(
                        div()
                            .mt_1()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("{mapping_count} 条映射 · {bound_count} 个绑定环境")),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.proxy.editing = index;
                        this.variables.error = None;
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
                    .flex()
                    .items_center()
                    .px_3()
                    .h(px(44.))
                    .gap_1()
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("代理管理"))
                    .child(div().flex_1())
                    .child(
                        IconButton::new(Icon::Plus, "新建代理")
                            .plain()
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "proxy-create".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let mut n = this.workspace.proxies.len() + 1;
                                while this
                                    .workspace
                                    .proxies
                                    .iter()
                                    .any(|p| p.name == format!("代理 {n}"))
                                {
                                    n += 1;
                                }
                                let settings = environment::ProxySettings {
                                    built_in: true,
                                    ..Default::default()
                                };
                                let input = this.new_proxy_input(&settings, cx);
                                let name = format!("代理 {n}");
                                this.proxy.profile_inputs.push(input);
                                let entry = Self::entry(&name, "代理名称", cx);
                                entry.update(cx, |entry, cx| entry.set_theme(this.theme, cx));
                                this.proxy.profile_names.push(entry);
                                this.proxy.editing = this.workspace.proxies.len();
                                this.workspace.proxies.push(environment::ProxyProfile {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    name,
                                    settings,
                                });
                                this.sync_proxy_binding_options(cx);
                                this.variables.error = None;
                                this.workspace.storage_dirty = true;
                                this.persist(cx);
                                cx.notify();
                            })),
                    ),
            )
            .child(list)
    }
}
