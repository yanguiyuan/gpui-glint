use super::*;

pub(crate) fn build_api_plugin_extensions(
    api: &Entity<Workbench>,
    on_close: Option<std::rc::Rc<dyn Fn(&mut Window, &mut gpui::App)>>,
) -> glint_plugin_host::PluginWorkspaceExtensions {
    let api_badges = api.downgrade();
    let api_sections = api.downgrade();
    glint_plugin_host::PluginWorkspaceExtensions {
        extra_badges: Some(std::rc::Rc::new(move |plugin, cx| {
            let has_kind = |kind| {
                plugin
                    .manifest
                    .contributions
                    .iter()
                    .any(|item| item.kind == kind)
            };
            if !(plugin.manifest.contributions.is_empty()
                || has_kind(plugins::HOOK)
                || has_kind(plugins::EVENT_DECODE))
            {
                return Vec::new();
            }
            let id = plugin.identity();
            let uses = api_badges
                .read_with(cx, |this, _| {
                    this.workspace
                        .requests_iter()
                        .filter(|r| {
                            r.draft.plugins.iter().any(|a| a.id == id)
                                || r.draft.event_decoder.as_ref().is_some_and(|a| a.id == id)
                        })
                        .count()
                })
                .unwrap_or(0);
            vec![format!("绑定 {uses} 个请求").into()]
        })),
        extra_detail_sections: Some(std::rc::Rc::new(move |plugin, theme, _, cx| {
            let plugin = plugin.clone();
            let mut sections = Vec::new();
            let _ = api_sections.update(cx, |this, cx| {
                let p = theme.palette();
                let upload_configs = plugins::presigned_upload_configs(&plugin);
                if !upload_configs.is_empty() {
                    let mut section =
                        div().flex().flex_col().gap_3().child(plugin_section_title(
                            "上传动作配置",
                            "插件清单提供默认值；修改自动保存并对所有工作区生效，留空即恢复默认值。",
                            theme,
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
                            let entry = this.custom_setting_entry(
                                &setting_key,
                                &item.default,
                                placeholder,
                                item.label.to_owned(),
                                move |value| presigned_upload::validate_setting(field_name, value),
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
                                    theme,
                                }
                                .render(&config.action_id),
                            );
                        }
                        let badge = if any_customized {
                            action_badge("已自定义", true, theme)
                        } else {
                            metadata_badge("插件默认", theme)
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
                                    .theme(theme)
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
                        let mut card = plugin_setting_card(theme)
                            .p_4()
                            .gap_4()
                            .min_w_0()
                            .child(head);
                        for field in fields {
                            card = card.child(field);
                        }
                        section = section.child(card);
                    }
                    sections.push(section.into_any_element());
                }

                let configs = plugins::header_action_configs(&plugin);
                if !configs.is_empty() {
                    let mut section =
                        div().flex().flex_col().gap_3().child(plugin_section_title(
                            "动作配置",
                            "修改自动保存，对所有工作区生效。留空使用插件默认值。",
                            theme,
                        ));
                    let placeholder_color = p.text;
                    for config in &configs {
                        let template_kind = match config.action {
                            plugins::BuiltinAction::Copy => HeaderSettingKind::CopyTemplate,
                            plugins::BuiltinAction::OpenUrl => HeaderSettingKind::UrlTemplate,
                        };
                        let headers_entry = this.header_setting_entry(
                            &config.headers_key,
                            &config.default_headers,
                            HeaderSettingKind::Headers,
                            cx,
                        );
                        let template_entry = this.header_setting_entry(
                            &config.template_key,
                            &config.default_template,
                            template_kind,
                            cx,
                        );
                        let (headers_customized, headers_error) = Workbench::setting_state(
                            &headers_entry,
                            &config.default_headers,
                            HeaderSettingKind::Headers,
                            cx,
                        );
                        let (template_customized, template_error) = Workbench::setting_state(
                            &template_entry,
                            &config.default_template,
                            template_kind,
                            cx,
                        );
                        let customized = headers_customized || template_customized;
                        let badge = if customized {
                            action_badge("已自定义", true, theme)
                        } else {
                            metadata_badge("插件默认", theme)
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
                                    .theme(theme)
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
                                    .hover(move |style| style.text_color(rgb(placeholder_color)))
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
                            theme,
                        }
                        .render(&config.action_id);
                        let template_field = SettingField {
                            field: "template",
                            label: config.template_label(),
                            entry: template_entry,
                            customized: template_customized,
                            error: template_error,
                            extra: Some(chips.into_any_element()),
                            theme,
                        }
                        .render(&config.action_id);
                        let card_id = config.action_id.clone();
                        section = section.child(
                            plugin_setting_card(theme)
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
                    sections.push(section.into_any_element());
                }
            });
            sections
        })),
        on_close,
        close_label: "返回请求".into(),
        host_app_id: "glint-api".into(),
        host_app_version: updater::VERSION.into(),
    }
}

impl Workbench {
    /// Generic installation-level setting editor (used by presigned upload & `plugin.setting`).
    pub(super) fn custom_setting_entry(
        &self,
        key: &str,
        default: &str,
        placeholder: &str,
        label: String,
        validate: impl Fn(&str) -> Result<(), String> + 'static,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        let mut cache = self.plugins.setting_entries.borrow_mut();
        if let Some(cached) = cache.get(key) {
            return cached.entry.clone();
        }
        let current = self
            .plugin_host
            .read(cx)
            .settings()
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_owned());
        let entry = Self::entry(&current, placeholder, cx);
        let key = key.to_owned();
        let watched = key.clone();
        let fallback = default.to_owned();
        let subscriptions = vec![cx.observe(&entry, move |this, entry, cx| {
            let typed = entry.read(cx).value().trim().to_owned();
            let value = if typed.is_empty() || typed == fallback {
                String::new()
            } else {
                typed
            };
            let previous = this
                .plugin_host
                .read(cx)
                .settings()
                .get(&watched)
                .cloned()
                .unwrap_or_default();
            if previous == value {
                return;
            }
            match this
                .plugin_host
                .update(cx, |host, cx| host.set_plugin_setting(&watched, &value, cx))
            {
                Err(error) => this.notice = error,
                Ok(()) => {
                    if let Err(error) = validate(&value) {
                        this.notice = format!("{label}不可用：{error}");
                    }
                }
            }
            cx.notify();
        })];
        let entry_clone = entry.clone();
        cache.insert(
            key,
            PluginSettingEntry {
                entry,
                _subscriptions: subscriptions,
            },
        );
        entry_clone
    }

    /// One editor per installation-level setting. The entity outlives re-renders, so typing keeps
    /// focus and every keystroke is persisted after validation.
    pub(super) fn header_setting_entry(
        &self,
        key: &str,
        default: &str,
        kind: HeaderSettingKind,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        let mut cache = self.plugins.setting_entries.borrow_mut();
        if let Some(cached) = cache.get(key) {
            return cached.entry.clone();
        }
        let current = self
            .plugin_host
            .read(cx)
            .settings()
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_owned());
        let entry = Self::entry(&current, default, cx);
        let key = key.to_owned();
        // The observer owns its own copy so the cache key stays usable below.
        let watched = key.clone();
        let fallback = default.to_owned();
        let subscriptions = vec![cx.observe(&entry, move |this, entry, cx| {
            let typed = entry.read(cx).value().trim().to_owned();
            // Storing the default as an empty value keeps the plugin's own setting authoritative.
            let value = if typed.is_empty() || typed == fallback {
                String::new()
            } else if kind == HeaderSettingKind::Headers {
                // Store the canonical lowercase list; unusable text is kept so the card can say why.
                match plugins::HeaderNames::parse_setting(&typed) {
                    Ok(names) => names.setting_text(),
                    Err(_) => typed,
                }
            } else {
                typed
            };
            let previous = this
                .plugin_host
                .read(cx)
                .settings()
                .get(&watched)
                .cloned()
                .unwrap_or_default();
            if previous == value {
                return;
            }
            match this
                .plugin_host
                .update(cx, |host, cx| host.set_plugin_setting(&watched, &value, cx))
            {
                Err(error) => this.notice = error,
                // An unusable setting hides the menu row, so report why while it is typed.
                Ok(()) => {
                    if let Err(error) = kind.validate(&value) {
                        this.notice = format!("{}不可用：{error}", kind.label());
                    }
                }
            }
            cx.notify();
        })];
        let entry_clone = entry.clone();
        cache.insert(
            key,
            PluginSettingEntry {
                entry: entry_clone,
                _subscriptions: subscriptions,
            },
        );
        entry
    }

    /// Whether a field overrides the plugin default, and why the typed value is unusable.
    pub(super) fn setting_state(
        entry: &Entity<TextEntry>,
        default: &str,
        kind: HeaderSettingKind,
        cx: &Context<Self>,
    ) -> (bool, Option<String>) {
        let typed = entry.read(cx).value().trim().to_owned();
        let customized = !typed.is_empty() && typed != default;
        let error = if customized {
            kind.validate(&typed).err()
        } else {
            None
        };
        (customized, error)
    }
}
