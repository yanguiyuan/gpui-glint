use super::*;

impl Workbench {
    pub(crate) fn open_plugin_manager(&mut self, cx: &mut Context<Self>) {
        self.page = crate::Page::Plugins;
        self.show_collection_menu = false;
        self.tree_menu = None;
        (self.plugins.catalog, self.plugins.errors) = plugins::catalog();
        cx.notify();
    }
    pub(crate) fn install_local_plugin(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择本地插件目录（包含 glint-plugin.json）".into()),
        });
        cx.spawn(async move |this, cx| {
            let result = async {
                let paths = picker
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?;
                let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                    return Ok(None);
                };
                cx.background_executor()
                    .spawn(async move { plugins::install_local_plugin(&path) })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(plugin)) => {
                    let message = format!(
                        "已安装本地插件：{} v{}",
                        plugin.manifest.name, plugin.manifest.version
                    );
                    (this.plugins.catalog, this.plugins.errors) = plugins::catalog();
                    this.notice = message.clone();
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("本地插件安装成功")
                                .kind(ToastKind::Success)
                                .description(message)
                                .duration(Some(std::time::Duration::from_secs(6))),
                            cx,
                        );
                    });
                    cx.notify();
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = format!("安装本地插件失败：{error}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("安装本地插件失败")
                                .kind(ToastKind::Error)
                                .description(error)
                                .duration(Some(std::time::Duration::from_secs(8))),
                            cx,
                        );
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn plugin_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let owner = cx.entity().downgrade();
        let p = self.theme.palette();
        let mut body = div().w_full().flex().flex_col().gap_3();
        let selected = self.plugins.selected_detail.as_deref().filter(|id| {
            self.plugins
                .catalog
                .iter()
                .any(|plugin| plugin.identity() == *id)
        });
        let showing_detail =
            self.plugins.manager_tab == 0 && (selected.is_some() || self.plugins.host_detail);
        if showing_detail {
            body = body
                .max_w(px(960.))
                .mx_auto()
                .gap_4()
                .debug_selector(|| "plugin-detail-layout".into());
        }
        if self.plugins.manager_tab == 1 {
            body = body.child(self.registry_configuration(cx));
        } else if self.plugins.host_detail {
            body = body.children(self.host_plugin_panel.clone());
        } else {
            if selected.is_none() {
                body = body
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(format!("已安装 · {} 个版本", self.plugins.catalog.len()))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Button::new("安装本地插件")
                                            .icon(Icon::FolderOpen)
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .debug_selector(|| "plugin-install-local".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.install_local_plugin(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("刷新已安装插件")
                                            .kind(ButtonKind::Plain)
                                            .size(ButtonSize::Small)
                                            .theme(self.theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                (this.plugins.catalog, this.plugins.errors) =
                                                    plugins::catalog();
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.text_muted))
                            .child("插件开关对所有工作区生效。禁用后保留绑定配置。"),
                    );
            } else {
                body = body.child(
                    div().flex().child(
                        plugin_details_back(self.theme)
                            .debug_selector(|| "plugin-detail-back".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plugins.selected_detail = None;
                                cx.notify();
                            })),
                    ),
                );
            }
            for (kind, label) in [
                ("内置", "内置插件"),
                ("本地", "本地插件"),
                ("远程", "远程插件"),
            ] {
                let mut group = plugin_group(label);
                let mut has_rows = false;
                for plugin in self
                    .plugins
                    .catalog
                    .iter()
                    .filter(|plugin| origin_label(plugin) == kind)
                {
                    let id = plugin.identity();
                    if selected.is_some_and(|selected| selected != id) {
                        continue;
                    }
                    let enabled = self.plugin_enabled(plugin);
                    let details_id = id.clone();
                    let toggle_id = id.clone();
                    let toggle_owner = cx.entity().downgrade();
                    let uses = self
                        .workspace
                        .requests_iter()
                        .filter(|r| {
                            r.draft.plugins.iter().any(|a| a.id == id)
                                || r.draft.event_decoder.as_ref().is_some_and(|a| a.id == id)
                        })
                        .count();
                    let mut badges = vec![
                        gpui::SharedString::from(format!("v{}", plugin.manifest.version)),
                        origin_label(plugin).into(),
                    ];
                    let has_kind = |kind| {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|item| item.kind == kind)
                    };
                    if plugin.manifest.contributions.is_empty()
                        || has_kind(plugins::HOOK)
                        || has_kind(plugins::EVENT_DECODE)
                    {
                        badges.push(format!("绑定 {uses} 个请求").into());
                    }
                    if has_kind(plugins::EVENT_DECODE) {
                        badges.push("事件解密".into());
                    }
                    if has_kind(plugins::HEADER_ACTION) && selected.is_none() {
                        badges.push("响应头动作".into());
                    }
                    if has_kind(plugins::OAUTH_PRESET) {
                        badges.push("授权预设".into());
                    }
                    if has_kind(plugins::PRESIGNED_UPLOAD) {
                        badges.push("快速上传".into());
                    }
                    if has_kind(plugins::COLLECTION_IMPORT) {
                        badges.push("集合导入".into());
                    }
                    if has_kind(plugins::SYNTAX_LANGUAGE) {
                        badges.push("语法高亮".into());
                    }
                    if has_kind(plugins::LANGUAGE_SERVER) {
                        badges.push("语言服务".into());
                    }
                    if has_kind(plugins::TEXT_TRANSFORM) {
                        badges.push("文本格式化".into());
                    }
                    if has_kind(plugins::MANAGED_APP) {
                        badges.push("应用管理".into());
                    }
                    if has_kind(plugins::WEB_TWEAK) {
                        badges.push("网页微调".into());
                    }
                    let toggle = Switch::new("")
                        .checked(enabled)
                        .theme(self.theme)
                        .on_change(move |enabled, _, cx| {
                            let _ = toggle_owner.update(cx, |this, cx| {
                                if let Err(error) = this.set_plugin_enabled(&toggle_id, enabled, cx)
                                {
                                    this.notice = error.clone();
                                    this.plugins.errors.push(error);
                                    cx.notify();
                                }
                            });
                        })
                        .render()
                        .id(format!("plugin-enabled-{id}"))
                        .debug_selector({
                            let id = id.clone();
                            move || format!("plugin-enabled-{id}")
                        });
                    let description = if has_kind(plugins::OAUTH_PRESET) {
                        "在 OAuth 2.0 中选择授权预设"
                    } else if has_kind(plugins::EVENT_DECODE) {
                        "解密 WebSocket 事件消息"
                    } else if has_kind(plugins::AGENT_TOOL) {
                        "向 Agent 提供可调用工具"
                    } else if has_kind(plugins::HEADER_ACTION) {
                        "在响应头右键菜单执行动作"
                    } else if has_kind(plugins::PRESIGNED_UPLOAD) {
                        "选择本地文件并自动完成预签名上传"
                    } else if has_kind(plugins::COLLECTION_IMPORT) {
                        "从外部格式导入请求集合"
                    } else if has_kind(plugins::SYNTAX_LANGUAGE)
                        && has_kind(plugins::LANGUAGE_SERVER)
                    {
                        "提供代码语法高亮与语言服务符号跳转"
                    } else if has_kind(plugins::SYNTAX_LANGUAGE) {
                        "为文件预览、代码块与 Diff 提供语言语法高亮"
                    } else if has_kind(plugins::LANGUAGE_SERVER) {
                        "为项目文件提供语言服务符号跳转与引用查找"
                    } else if has_kind(plugins::TEXT_TRANSFORM) {
                        "在输入框与编辑器选中文本右键菜单中提供文本格式化转换"
                    } else if has_kind(plugins::MANAGED_APP) {
                        "向应用管理添加可安装、更新和卸载的开发工具"
                    } else if has_kind(plugins::WEB_TWEAK) {
                        "对挂载的 Web 应用注入自定义样式、DOM 增强脚本与工具栏动作"
                    } else {
                        "在请求发送前执行动作"
                    };
                    let summary = plugin_summary(
                        plugin.manifest.name.clone(),
                        badges,
                        description,
                        self.theme,
                    );
                    if selected.is_none() {
                        has_rows = true;
                        group = group.child(plugin_row(
                            summary
                                .id(format!("installed-{id}"))
                                .debug_selector(move || format!("plugin-row-{details_id}"))
                                .cursor_pointer()
                                .hover(|style| style.bg(rgb(p.panel)))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.plugins.selected_detail = Some(id.clone());
                                    cx.notify();
                                })),
                            toggle,
                        ));
                        continue;
                    }
                    let extensions = if plugin.manifest.contributions.is_empty() {
                        plugin.manifest.hooks.iter().cloned().collect::<Vec<_>>()
                    } else {
                        plugin
                            .manifest
                            .contributions
                            .iter()
                            .map(|c| c.kind.clone())
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect()
                    }
                    .join(" · ");
                    let capabilities = if plugin.manifest.capabilities.is_empty() {
                        "无".to_owned()
                    } else {
                        plugin
                            .manifest
                            .capabilities
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" · ")
                    };
                    let metadata = plugin_card_details(self.theme)
                        .bg(rgb(p.surface_subtle))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.text))
                                .child("插件信息"),
                        )
                        .child(
                            plugin_meta_item("插件 ID", plugin.manifest.id.clone(), self.theme)
                                .debug_selector({
                                    let id = id.clone();
                                    move || format!("plugin-details-body-{id}")
                                }),
                        )
                        .child(plugin_meta_item("扩展点", extensions, self.theme))
                        .child(plugin_meta_item("权限", capabilities, self.theme));
                    let mut details = div().flex().flex_col().gap_5().child(metadata);
                    // Presigned upload actions: defaults come from manifest, overrides persist to SQLite.
                    let upload_configs = plugins::presigned_upload_configs(plugin);
                    if !upload_configs.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "上传动作配置",
                                "插件清单提供默认值；修改自动保存并对所有工作区生效，留空即恢复默认值。",
                                self.theme,
                            ));
                        for config in &upload_configs {
                            let items = config.spec.setting_items();
                            let mut fields = Vec::with_capacity(items.len());
                            let mut any_customized = false;
                            let mut reset_targets = Vec::with_capacity(items.len());
                            for item in items {
                                let setting_key = presigned_upload::setting_key(
                                    &config.identity,
                                    &config.action_id,
                                    item.field,
                                );
                                let field_name = item.field;
                                let placeholder = if item.default.is_empty() {
                                    item.hint
                                } else {
                                    item.default.as_str()
                                };
                                let entry = self.custom_setting_entry(
                                    &setting_key,
                                    &item.default,
                                    placeholder,
                                    item.label.to_owned(),
                                    move |value| {
                                        presigned_upload::validate_setting(field_name, value)
                                    },
                                    cx,
                                );
                                let typed = entry.read(cx).value().trim().to_owned();
                                let customized = !typed.is_empty() && typed != item.default;
                                any_customized |= customized;
                                let error =
                                    presigned_upload::validate_setting(field_name, &typed).err();
                                reset_targets.push((entry.clone(), item.default.clone()));
                                let hint_el = div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(item.hint)
                                    .into_any_element();
                                fields.push(
                                    SettingField {
                                        field: item.field,
                                        label: item.label,
                                        entry,
                                        customized,
                                        error,
                                        extra: Some(hint_el),
                                        theme: self.theme,
                                    }
                                    .render(&config.action_id),
                                );
                            }
                            let badge = if any_customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            };
                            let mut head = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .pb_3()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .bg(rgb(p.accent_tint))
                                        .text_color(rgb(p.accent))
                                        .child(Icon::Upload.render(15.)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(13.))
                                                .text_color(rgb(p.text))
                                                .child(config.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(config.action_id.clone()),
                                        ),
                                )
                                .child(badge);
                            if any_customized {
                                head = head.child(
                                    Button::new("恢复默认")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            for (entry, default) in &reset_targets {
                                                entry.update(cx, |entry, cx| {
                                                    entry.set_value(default.clone(), cx)
                                                });
                                            }
                                        })),
                                );
                            }
                            let mut card = plugin_setting_card(self.theme)
                                .p_4()
                                .gap_4()
                                .min_w_0()
                                .child(head);
                            for field in fields {
                                card = card.child(field);
                            }
                            section = section.child(card);
                        }
                        details = details.child(section);
                    }

                    // Generic `plugin.setting` contributions declared by any plugin.
                    let generic_settings = plugins::plugin_setting_configs(plugin);
                    if !generic_settings.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "插件配置",
                                "插件清单提供默认值；修改自动保存，脚本可通过 setting.get 读取最新值。",
                                self.theme,
                            ));
                        let mut any_customized = false;
                        let mut reset_targets = Vec::with_capacity(generic_settings.len());
                        let mut rows = Vec::with_capacity(generic_settings.len());
                        for cfg in &generic_settings {
                            let placeholder = cfg
                                .placeholder
                                .as_deref()
                                .filter(|s| !s.is_empty())
                                .unwrap_or(cfg.default.as_str());
                            let entry = self.custom_setting_entry(
                                &cfg.key,
                                &cfg.default,
                                placeholder,
                                cfg.title.clone(),
                                |value| {
                                    if value.len() > plugins::MAX_HEADER_TEMPLATE {
                                        Err(format!(
                                            "配置值不能超过 {} 个字符",
                                            plugins::MAX_HEADER_TEMPLATE
                                        ))
                                    } else {
                                        Ok(())
                                    }
                                },
                                cx,
                            );
                            let typed = entry.read(cx).value().trim().to_owned();
                            let customized = !typed.is_empty() && typed != cfg.default;
                            any_customized |= customized;
                            reset_targets.push((entry.clone(), cfg.default.clone()));
                            let status = if customized {
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(self.theme.color(0x258545)))
                                    .child("已自动保存")
                            } else {
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("使用默认值")
                            };
                            let mut field = div()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_size(px(12.))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(p.text))
                                                        .child(cfg.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.))
                                                        .text_color(rgb(p.text_muted))
                                                        .child(cfg.setting_id.clone()),
                                                ),
                                        )
                                        .child(status),
                                )
                                .child(
                                    div()
                                        .h(px(34.))
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .rounded(px(7.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface))
                                        .child(entry),
                                );
                            if let Some(description) = &cfg.description {
                                field = field.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(description.clone()),
                                );
                            }
                            rows.push(field);
                        }
                        let mut head = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pb_3()
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .child(if any_customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            });
                        if any_customized {
                            head = head.child(
                                Button::new("恢复默认")
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Mini)
                                    .theme(self.theme)
                                    .render()
                                    .on_click(cx.listener(move |_, _, _, cx| {
                                        for (entry, default) in &reset_targets {
                                            entry.update(cx, |entry, cx| {
                                                entry.set_value(default.clone(), cx)
                                            });
                                        }
                                    })),
                            );
                        }
                        let mut card = plugin_setting_card(self.theme)
                            .p_4()
                            .gap_4()
                            .min_w_0()
                            .child(head);
                        for row in rows {
                            card = card.child(row);
                        }
                        section = section.child(card);
                        details = details.child(section);
                    }

                    // Declarative actions are configured per installation, here.
                    let configs = plugins::header_action_configs(plugin);
                    if !configs.is_empty() {
                        let mut section =
                            div().flex().flex_col().gap_3().child(plugin_section_title(
                                "动作配置",
                                "修改自动保存，对所有工作区生效。留空使用插件默认值。",
                                self.theme,
                            ));
                        let placeholder_color = p.text;
                        for config in &configs {
                            let template_kind = match config.action {
                                plugins::BuiltinAction::Copy => HeaderSettingKind::CopyTemplate,
                                plugins::BuiltinAction::OpenUrl => HeaderSettingKind::UrlTemplate,
                            };
                            let headers_entry = self.header_setting_entry(
                                &config.headers_key,
                                &config.default_headers,
                                HeaderSettingKind::Headers,
                                cx,
                            );
                            let template_entry = self.header_setting_entry(
                                &config.template_key,
                                &config.default_template,
                                template_kind,
                                cx,
                            );
                            let (headers_customized, headers_error) = Self::setting_state(
                                &headers_entry,
                                &config.default_headers,
                                HeaderSettingKind::Headers,
                                cx,
                            );
                            let (template_customized, template_error) = Self::setting_state(
                                &template_entry,
                                &config.default_template,
                                template_kind,
                                cx,
                            );
                            let customized = headers_customized || template_customized;
                            let badge = if customized {
                                action_badge("已自定义", true, self.theme)
                            } else {
                                metadata_badge("插件默认", self.theme)
                            };
                            let action_icon = match config.action {
                                plugins::BuiltinAction::Copy => Icon::Copy,
                                plugins::BuiltinAction::OpenUrl => Icon::Globe,
                            };
                            let mut head = div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_2()
                                .pb_3()
                                .border_b_1()
                                .border_color(rgb(p.border))
                                .child(
                                    div()
                                        .size(px(30.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(7.))
                                        .bg(rgb(p.accent_tint))
                                        .text_color(rgb(p.accent))
                                        .child(action_icon.render(15.)),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(13.))
                                                .text_color(rgb(p.text))
                                                .child(config.title.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(p.text_muted))
                                                .child(config.action_id.clone()),
                                        ),
                                )
                                .child(badge);
                            if customized {
                                let reset_headers = headers_entry.clone();
                                let reset_headers_default = config.default_headers.clone();
                                let reset_template = template_entry.clone();
                                let reset_template_default = config.default_template.clone();
                                head = head.child(
                                    Button::new("恢复默认")
                                        .kind(ButtonKind::Plain)
                                        .size(ButtonSize::Mini)
                                        .theme(self.theme)
                                        .render()
                                        .debug_selector(move || {
                                            format!("header-reset-{}", config.action_id)
                                        })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            reset_headers.update(cx, |entry, cx| {
                                                entry.set_value(reset_headers_default.clone(), cx)
                                            });
                                            reset_template.update(cx, |entry, cx| {
                                                entry.set_value(reset_template_default.clone(), cx)
                                            });
                                        })),
                                );
                            }
                            let mut chips = div().flex().flex_wrap().items_center().gap_1().child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child("插入变量"),
                            );
                            for (index, placeholder) in [
                                plugins::HEADER_NAME_PLACEHOLDER,
                                plugins::HEADER_VALUE_PLACEHOLDER,
                                plugins::HEADER_STATUS_PLACEHOLDER,
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                let insert_into = template_entry.clone();
                                let chip_debug = config.action_id.clone();
                                chips = chips.child(
                                    div()
                                        .id(format!(
                                            "header-placeholder-{}-{index}",
                                            config.action_id
                                        ))
                                        .h(px(20.))
                                        .px_2()
                                        .flex()
                                        .items_center()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(rgb(p.border))
                                        .bg(rgb(p.surface))
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .cursor_pointer()
                                        .hover(move |style| {
                                            style.text_color(rgb(placeholder_color))
                                        })
                                        .debug_selector(move || {
                                            format!(
                                                "header-template-placeholder-{chip_debug}-{index}"
                                            )
                                        })
                                        .child(match index {
                                            0 => "响应头名称",
                                            1 => "响应头值",
                                            _ => "状态码",
                                        })
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            insert_into.update(cx, |entry, cx| {
                                                entry.insert_text(placeholder, cx)
                                            });
                                        })),
                                );
                            }
                            let headers_hint = div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child(
                                    "* 表示全部；多个名称用逗号分隔，如 location, content-location",
                                )
                                .into_any_element();
                            let headers_field = SettingField {
                                field: "headers",
                                label: "匹配响应头",
                                entry: headers_entry,
                                customized: headers_customized,
                                error: headers_error,
                                extra: Some(headers_hint),
                                theme: self.theme,
                            }
                            .render(&config.action_id);
                            let template_field = SettingField {
                                field: "template",
                                label: config.template_label(),
                                entry: template_entry,
                                customized: template_customized,
                                error: template_error,
                                extra: Some(chips.into_any_element()),
                                theme: self.theme,
                            }
                            .render(&config.action_id);
                            let card_id = config.action_id.clone();
                            section = section.child(
                                plugin_setting_card(self.theme)
                                    .p_4()
                                    .gap_4()
                                    .min_w_0()
                                    .debug_selector(move || format!("header-action-{card_id}"))
                                    .child(head)
                                    .children(config.value_filter.as_ref().map(|filter| {
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.text_muted))
                                            .child(format!("值谓词 {filter}"))
                                    }))
                                    .child(headers_field)
                                    .child(template_field),
                            );
                        }
                        details = details.child(section);
                    }

                    let mut card = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(plugin_row(
                            summary,
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(if enabled { "已启用" } else { "已停用" }),
                                )
                                .child(toggle),
                        ))
                        .child(details);
                    let mut actions = div().flex().flex_wrap().items_center().gap_2();
                    let agent_tool = self.host_shell.is_some()
                        && plugin
                            .manifest
                            .contributions
                            .iter()
                            .any(|c| c.kind == plugins::AGENT_TOOL);
                    if agent_tool {
                        let fingerprint =
                            gpui_glint::plugins::Approval::for_plugin(plugin).fingerprint;
                        let approved = self.plugins.approved_agent.contains(&fingerprint);
                        actions = actions.child(
                            Button::new(if approved {
                                "撤销 Agent 工具授权"
                            } else {
                                "授权 Agent 调用此版本的工具"
                            })
                            .kind(ButtonKind::Plain)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Err(error) = this.set_agent_tool_approval(
                                        fingerprint.clone(),
                                        !approved,
                                        cx,
                                    ) {
                                        this.plugins.errors.push(error);
                                        cx.notify();
                                    }
                                },
                            )),
                        );
                    }
                    if let Some(origin) = &plugin.origin {
                        let origin = origin.clone();
                        let plugin_id = plugin.manifest.id.clone();
                        let version = plugin.manifest.version.clone();
                        actions = actions.child(
                            Button::new("卸载此版本")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let origin = origin.clone();
                                    let plugin_id = plugin_id.clone();
                                    let version = version.clone();
                                    this.registry_operation(
                                        move || {
                                            let store = plugins::registry_store()?;
                                            let record = store
                                                .installed()?
                                                .into_iter()
                                                .find(|r| {
                                                    r.source.id().ok().as_ref()
                                                        == Some(&origin.source_id)
                                                        && r.release.sha256 == origin.package_sha256
                                                })
                                                .ok_or("找不到已安装版本")?;
                                            store.uninstall(
                                                &record.source.name,
                                                &plugin_id,
                                                &version,
                                            )?;
                                            Ok(vec![])
                                        },
                                        true,
                                        cx,
                                    );
                                })),
                        );
                    }
                    let local_plugin = origin_label(plugin) == "本地";
                    if local_plugin {
                        let plugin_id = plugin.manifest.id.clone();
                        let plugin_name = plugin.manifest.name.clone();
                        actions = actions.child(
                            Button::new("卸载本地插件")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    match plugins::uninstall_local_plugin(&plugin_id) {
                                        Ok(()) => {
                                            this.plugins.selected_detail = None;
                                            (this.plugins.catalog, this.plugins.errors) =
                                                plugins::catalog();
                                            let message = format!("已卸载本地插件：{plugin_name}");
                                            this.notice = message.clone();
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("已卸载本地插件")
                                                        .kind(ToastKind::Success)
                                                        .description(message)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(5),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                        Err(error) => {
                                            this.notice = format!("卸载本地插件失败：{error}");
                                            this.toasts.update(cx, |host, cx| {
                                                host.push(
                                                    Toast::new("卸载本地插件失败")
                                                        .kind(ToastKind::Error)
                                                        .description(error)
                                                        .duration(Some(
                                                            std::time::Duration::from_secs(8),
                                                        )),
                                                    cx,
                                                );
                                            });
                                        }
                                    }
                                    cx.notify();
                                })),
                        );
                    }
                    if agent_tool || plugin.origin.is_some() || local_plugin {
                        card = card.child(actions);
                    }
                    body = body.child(card);
                }
                if has_rows {
                    body = body.child(group);
                }
            }
            if selected.is_none()
                && let Some(panel) = self.host_plugin_panel.clone()
            {
                body = body.child(plugin_group("桌面适配").child(panel));
            }
            if selected.is_none()
                && let Ok(path) = plugins::directory()
            {
                body = body.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(format!(
                            "本地开发目录：{}",
                            gpui_glint::paths::display_path(path)
                        )),
                );
            }
            for error in &self.plugins.errors {
                body = body.child(error.clone());
            }
            if let Some(message) = &self.registry.message {
                body = body.child(div().text_size(px(11.)).child(message.clone()));
            }
        }
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .when(!showing_detail, |page| {
                page.child(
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
                                .flex_shrink_0()
                                .mr_4()
                                .font_weight(FontWeight::MEDIUM)
                                .child("插件管理"),
                        )
                        .child(
                            SegmentedControl::new([
                                SegmentOption::new("已安装插件"),
                                SegmentOption::new("插件源"),
                            ])
                            .id("plugin-manager-sections")
                            .selected(self.plugins.manager_tab)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.plugins.manager_tab = index;
                                    this.plugins.selected_detail = None;
                                    cx.notify();
                                });
                            })
                            .render()
                            .debug_selector(|| "plugin-manager-sections".into()),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("返回请求")
                                .kind(ButtonKind::Plain)
                                .size(ButtonSize::Mini)
                                .theme(self.theme)
                                .render()
                                .debug_selector(|| "close-plugin-manager".into())
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.page == crate::Page::Plugins {
                                        this.page = crate::Page::Requests;
                                    }
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .id((
                        "plugin-manager-scroll",
                        if showing_detail {
                            2
                        } else {
                            self.plugins.manager_tab
                        },
                    ))
                    .debug_selector(|| "plugin-manager-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_5()
                    .child(body),
            )
    }
}
