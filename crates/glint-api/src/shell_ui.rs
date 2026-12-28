//! Workbench shell, navigation, request tabs, layout, and root rendering.

use super::*;

impl Workbench {
    fn workspace_status(&self, cx: &App) -> gpui_glint::components::WorkspaceStatusBar {
        use crate::Page;
        use gpui_glint::components::WorkspaceStatusBar as Bar;
        match self.page {
            Page::Vault => self.vault.read(cx).status_bar(),
            Page::Environments => Bar::text(
                format!(
                    "环境管理  ›  {}",
                    self.environment_name(self.variables.read(cx).editing_environment_index())
                ),
                format!("当前使用  ·  {}", self.environment_name(self.selected_environment(cx))),
            ),
            Page::Proxies => Bar::text(
                "代理管理",
                format!("{} 个代理", self.workspace.proxies.len()),
            ),
            Page::Plugins => Bar::text(
                "插件管理",
                format!("已安装 {} 个版本", self.plugin_host.read(cx).catalog().len()),
            ),
            Page::Mcp => Bar::text(
                "MCP 调用记录",
                format!("共 {} 条记录", self.mcp_history.read(cx).total()),
            ),
            Page::History => match self.workspace.request(self.active) {
                Some(request) => Bar::text(
                    format!("请求历史  ›  {}", request.name),
                    format!("{} 条记录", request.history.len()),
                ),
                None => Bar::text("请求历史", "未选择请求"),
            },
            Page::Requests => {
                let context = self
                    .workspace
                    .request(self.active)
                    .map(|request| format!("API  ›  {}", request.name))
                    .unwrap_or_else(|| "API 请求".to_owned());
                let environment = self.environment_name(self.selected_environment(cx));
                let status = if self.sending.is_some() {
                    format!("{environment}  ·  发送中")
                } else if self.error.is_some() {
                    format!("{environment}  ·  请求失败")
                } else if let Some(code) = self.status {
                    format!("{environment}  ·  HTTP {code}")
                } else {
                    format!("{environment}  ·  {} 个请求", self.workspace.len())
                };
                Bar::text(context, status)
            }
        }
    }

    pub(super) fn topbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let request_controls = self.page != crate::Page::Vault
            && self.page != crate::Page::Proxies
            && self.page != crate::Page::Mcp
            && self.page != crate::Page::Plugins
            && self.page != crate::Page::Environments;
        div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(if self.host_shell.is_some() {
                0.
            } else if cfg!(target_os = "macos") {
                80.
            } else {
                16.
            }))
            .pr_3()
            .text_size(px(12.))
            .when(self.host_shell.is_none(), |bar| {
                bar.child(img(app_icon::image()).size(px(22.)).flex_shrink_0())
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Glint API"))
            })
            .when(self.page != crate::Page::Vault, |bar| {
                bar.child(self.workspace_trigger(cx)).child(
                    div()
                        .text_color(rgb(self.theme(cx).palette().text_muted))
                        .opacity(0.45)
                        .child("/"),
                )
            })
            .child(
                div()
                    .text_color(rgb(self.theme(cx).palette().text_muted))
                    .child(if self.page == crate::Page::Vault {
                        "密码箱".into()
                    } else if self.page == crate::Page::Proxies {
                        "代理管理".into()
                    } else if self.page == crate::Page::Mcp {
                        "MCP".into()
                    } else if self.page == crate::Page::Plugins {
                        "插件管理".into()
                    } else if self.page == crate::Page::Environments {
                        format!(
                            "环境管理 / {}",
                            self.environment_name(
                                self.variables.read(cx).editing_environment_index()
                            )
                        )
                    } else {
                        self.workspace
                            .request(self.active)
                            .map(|request| {
                                if request.group.is_empty() {
                                    request.collection.clone()
                                } else {
                                    format!(
                                        "{} / {}",
                                        request.collection,
                                        request.group.replace('/', " / ")
                                    )
                                }
                            })
                            .unwrap_or_else(|| "暂无请求".into())
                    }),
            )
            .child(gpui_glint::components::window_drag_region())
            .when(request_controls, |bar| {
                bar.child(
                    div()
                        .id("open-command-search")
                        .w(px(240.))
                        .h(px(30.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(self.theme(cx).palette().border))
                        .bg(rgb(self.theme(cx).palette().panel))
                        .text_color(rgb(self.theme(cx).palette().text_muted))
                        .text_size(px(11.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(self.theme(cx).palette().surface)))
                        .child(Icon::Search.render(15.).flex_shrink_0())
                        .child(div().flex_1().child("搜索命令与请求"))
                        .child(div().flex_shrink_0().text_size(px(10.)).child(
                            if cfg!(target_os = "macos") {
                                "⌘ K"
                            } else {
                                "Ctrl K"
                            },
                        ))
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_commands(window, cx)),
                        ),
                )
            })
            .when(request_controls, |bar| {
                bar.child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(|| "global-environment-selector".into())
                        .child(self.environment.clone()),
                )
            })
            .when(!self.background_tasks.host, |bar| {
                bar.child(self.background_tasks_menu(cx))
            })
            .when(request_controls, |bar| {
                bar.child(
                    IconButton::new(Icon::Sidebar, "展开或收起记录")
                        .theme(self.theme(cx))
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(editor) = this.shared_request_editor(this.active) {
                                editor.update(cx, |editor, cx| {
                                    editor.show_activity = !editor.show_activity;
                                    cx.notify();
                                });
                            } else {
                                this.show_activity = !this.show_activity;
                            }
                            cx.notify();
                        })),
                )
            })
    }

    pub(super) fn rail(&self, cx: &mut Context<Self>) -> gpui::Div {
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .py_3()
            .child(
                IconButton::new(Icon::Folders, "请求集合")
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Requests;
                        this.show_collection_menu = false;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Globe, "环境变量")
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Environments;
                        let selected = this.selected_environment(cx);
                        this.variables.update(cx, |view, cx| {
                            view.select_editing_environment(selected, true, cx);
                        });
                        this.show_collection_menu = false;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Shuffle, "代理管理")
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Proxies, |button| {
                        button.bg(rgb(self.theme(cx).palette().accent_tint))
                    })
                    .debug_selector(|| "open-proxy-manager".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Proxies;
                        this.variables
                            .update(cx, |view, cx| view.set_error(None, cx));
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Puzzle, "插件管理")
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "open-plugin-manager".into())
                    .on_click(cx.listener(|this, _, _, cx| this.open_plugin_manager(cx))),
            )
            .child(
                IconButton::new(Icon::Clock, "请求历史")
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::History;
                        this.activity = 1;
                        this.show_activity = true;
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::Workflow, "MCP 调用历史")
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Mcp, |button| {
                        button.bg(rgb(self.theme(cx).palette().accent_tint))
                    })
                    .debug_selector(|| "open-mcp-history".into())
                    .on_click(cx.listener(|this, _, _, cx| this.open_mcp_history(cx))),
            )
            .child(
                IconButton::new(Icon::Key, "密码箱")
                    .theme(self.theme(cx))
                    .render()
                    .when(self.page == crate::Page::Vault, |button| {
                        button.bg(rgb(self.theme(cx).palette().accent_tint))
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.page = crate::Page::Vault;
                        this.directory_settings = None;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(self.update.clone())
            .child(
                IconButton::new(Icon::Settings, "切换明暗主题")
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
            )
    }

    pub(super) fn workspace(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = self.theme(cx).palette();
        if self
            .request_binding
            .as_ref()
            .is_some_and(|binding| binding.detached)
        {
            return div()
                .size_full()
                .p_5()
                .child("请求已删除、工作区已切换或主窗口已关闭。此窗口已停止编辑和执行。")
                .into_any_element();
        }
        if self.workspace.is_empty() {
            return gpui_glint::components::EmptyState::new("暂无请求")
                .bg(p.surface)
                .theme(self.theme(cx))
                .action(
                    Button::new(if self.workspace.collections.is_empty() {
                        "创建集合"
                    } else {
                        "新建请求"
                    })
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.add_request(cx))),
                )
                .render_div()
                .into_any_element();
        }
        let draft = self.snapshot(cx);
        let dirty = self.version_modified(self.active, &draft);
        let select_owner = cx.entity();
        let close_owner = select_owner.clone();
        let context_owner = select_owner.clone();
        let add_owner = select_owner.clone();
        let tabs = ClosableTabs::new(self.tabs.iter().map(|&i| {
            let r = &self.workspace.entries[i].request;
            let method = if i == self.active {
                &draft.method
            } else {
                &r.draft.method
            };
            ClosableTab::new(i as u64, format!("{method}  {}", r.name))
                .modified(i == self.active && dirty)
        }))
        .selected(Some(self.active as u64))
        .fill_height()
        .content_padding(0.)
        .on_select(move |id, _, app| {
            select_owner.update(app, |this, cx| this.choose(id as usize, cx));
        })
        .on_close(move |id, _, app| {
            close_owner.update(app, |this, cx| {
                let id = id as usize;
                if this.tabs.len() > 1 {
                    this.tabs.retain(|&i| i != id);
                    if this.active == id {
                        this.choose(this.tabs[0], cx);
                    }
                    cx.notify();
                }
            });
        })
        .on_context(move |id, position, window, app| {
            context_owner.update(app, |this, cx| {
                this.tab_menu = Some((id as usize, position));
                this.show_collection_menu = false;
                this.tree_menu = None;
                window.focus(&this.focus, cx);
                cx.notify();
            });
        })
        .on_add(move |window, app| {
            add_owner.update(app, |this, cx| this.open_commands(window, cx));
        });
        if let Some(editor) = self.shared_request_editor(self.active) {
            return tabs
                .content(self.active as u64, div().size_full().child(editor))
                .into_any_element();
        }
        let top = div()
            .px_5()
            .py_4()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.request_name_view(cx))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .gap(px(8.))
                            .child(
                                Button::new("保存")
                                    .icon(Icon::Save)
                                    .kind(ButtonKind::Plain)
                                    .size(ButtonSize::Regular)
                                    .theme(self.theme(cx))
                                    .render()
                                    .debug_selector(|| "request-save".into())
                                    .text_size(px(12.))
                                    .px(px(10.))
                                    .bg(rgb(p.panel))
                                    .border_color(rgb(p.panel))
                                    .text_color(rgb(p.text_muted))
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .debug_selector(|| "request-endpoint".into())
                            .flex_1()
                            .min_w_0()
                            .child(self.endpoint.clone()),
                    )
                    .child(
                        Button::new(if self.ws.read(cx).commands.is_some() {
                            "断开"
                        } else if self.sending.is_some() {
                            "取消  ×"
                        } else if draft.method == "WS" {
                            "连接"
                        } else {
                            "发送  ↗"
                        })
                        .when(self.ws.read(cx).commands.is_some(), |button| {
                            button.kind(ButtonKind::Danger)
                        })
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "request-send".into())
                        .on_click(cx.listener(|this, _, _, cx| this.send(cx))),
                    ),
            );
        let mut config_tabs = div()
            .h(px(37.))
            .flex_shrink_0()
            .px_5()
            .flex()
            .items_center()
            .gap_5()
            .border_b_1()
            .border_color(rgb(p.border));
        for (i, label) in [
            "参数",
            "身份验证",
            "请求头",
            "请求体",
            "请求设置",
            "前置动作",
            "后置动作",
        ]
        .iter()
        .enumerate()
        {
            config_tabs = config_tabs.child(
                tab_button(label, self.config == i, self.theme(cx))
                    .debug_selector(move || format!("request-config-{i}").into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.config = i;
                        if i == 4 {
                            this.ws_refresh_decoder_select(cx);
                        }
                        this.pair_delete = None;
                        this.sync_pair_tables(cx);
                        cx.notify();
                    })),
            );
        }
        let islands = self.theme(cx).uses_floating_islands();
        let content = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(p.surface)))
            .child(top)
            .child(config_tabs)
            .child(self.configuration(cx))
            .child(
                div()
                    .id("request-response-resize-handle")
                    .debug_selector(|| "request-response-resize-handle".into())
                    .w_full()
                    .h(px(8.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .cursor(gpui::CursorStyle::ResizeUpDown)
                    .hover(move |style| style.bg(rgb(p.surface_subtle)))
                    .child(div().w_full().h(px(1.)).bg(rgb(p.border)))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.request_resize_start = Some((
                                event.position.y,
                                this.request_config_height
                                    .unwrap_or_else(|| this.default_configuration_height(cx)),
                            ));
                            cx.notify();
                        }),
                    ),
            )
            .child(self.response_panel(cx))
            .child(
                div()
                    .h(px(25.))
                    .flex_shrink_0()
                    .px_4()
                    .flex()
                    .items_center()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .overflow_hidden()
                    .child(self.notice.clone()),
            );
        if self.request_binding.is_some() {
            content.into_any_element()
        } else {
            tabs.content(self.active as u64, content).into_any_element()
        }
    }
    /// 按方向批量关闭标签页，被点击的标签始终保留；若当前标签被关闭则切到被点击的标签。

    pub(super) fn close_tabs_around(
        &mut self,
        keep: usize,
        mode: TabCloseMode,
        cx: &mut Context<Self>,
    ) {
        self.tab_menu = None;
        let Some(position) = self.tabs.iter().position(|&i| i == keep) else {
            cx.notify();
            return;
        };
        let before = self.tabs.len();
        self.tabs = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(index, _)| match mode {
                TabCloseMode::Others => *index == position,
                TabCloseMode::Left => *index >= position,
                TabCloseMode::Right => *index <= position,
            })
            .map(|(_, &i)| i)
            .collect();
        let closed = before - self.tabs.len();
        if closed == 0 {
            cx.notify();
            return;
        }
        if !self.tabs.contains(&self.active) {
            self.choose(keep, cx);
        }
        self.notice = format!("已关闭 {closed} 个标签页");
        cx.notify();
    }
    /// 标签页右键菜单。

    pub(super) fn tab_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (index, position) = self.tab_menu?;
        let tab_position = self.tabs.iter().position(|&i| i == index)?;
        let weak_dismiss = cx.entity().downgrade();
        Some(
            gpui_glint::components::ContextMenu::new("request-tab-context-menu", position)
                .width(200.)
                .theme(self.theme(cx))
                .priority(50)
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        if this.tab_menu.take().is_some() {
                            cx.notify();
                        }
                    });
                })
                .child(
                    MenuItem::new("tab-open-window", "在独立窗口中打开")
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "tab-open-window".into())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_request_window(index, window, cx);
                        })),
                )
                .child(
                    MenuItem::new("tab-open-snapshot", "打开只读快照")
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "tab-open-snapshot".into())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_request_preview(index, window, cx)
                        })),
                )
                .child(gpui_glint::components::menu_separator(self.theme(cx)))
                .child(
                    MenuItem::new("tab-close-others", "关闭其他标签页")
                        .disabled(self.tabs.len() <= 1)
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "tab-close-others".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_tabs_around(index, TabCloseMode::Others, cx);
                        })),
                )
                .child(
                    MenuItem::new("tab-close-left", "关闭左侧标签页")
                        .disabled(tab_position == 0)
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "tab-close-left".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_tabs_around(index, TabCloseMode::Left, cx);
                        })),
                )
                .child(
                    MenuItem::new("tab-close-right", "关闭右侧标签页")
                        .disabled(tab_position + 1 == self.tabs.len())
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(|| "tab-close-right".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.close_tabs_around(index, TabCloseMode::Right, cx);
                        })),
                )
                .render(cx),
        )
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            self.activate_html_window(window, cx);
            if self.html_preview
                && self.response_data.as_ref().is_some_and(|response| {
                    response.language() == "html"
                        && self.html_webview_source.as_deref() != Some(response.text.as_str())
                })
            {
                self.preview_html(window, cx);
            }
        }
        if let Some(pending) = &self.duplicate_version {
            if !pending.focus.is_focused(window) {
                window.focus(&pending.focus, cx);
            }
        }
        if self.pending_focus_root {
            self.pending_focus_root = false;
            window.focus(&self.focus, cx);
        }
        if self.group_edit.is_some() && !self.group_dialog_open {
            window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        }
        self.group_dialog_open = self.group_edit.is_some();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(view) = &self.html_webview {
            let visible = self.html_preview
                && self.sending.is_none()
                && self.error.is_none()
                && self.response_data.is_some()
                && self.page != crate::Page::Proxies
                && self.page != crate::Page::Environments
                && self.page != crate::Page::Plugins
                && self.page != crate::Page::Mcp
                && !self.curl.read(cx).is_open()
                && !self.workspaces.read(cx).is_open()
                && !self.workspace_transfer.read(cx).is_open()
                && self.group_edit.is_none()
                && self.duplicate_version.is_none()
                && self.directory_settings.is_none()
                && self.response_tab == 0
                && !self.commands.read(cx).is_open();
            if let Err(error) = view.update(cx, |view, cx| view.set_visible(visible, cx)) {
                self.notice = format!("WebView 显隐失败：{error}");
            }
        }
        let _ = &self.subscriptions;
        let content = div()
            .w_full()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .child(if self.page == crate::Page::Vault {
                div().size_full().child(self.vault.clone()).into_any_element()
            } else if self.page == crate::Page::Proxies {
                div().size_full().child(self.proxy.clone()).into_any_element()
            } else if self.page == crate::Page::Mcp {
                div()
                    .size_full()
                    .child(self.mcp_history.clone())
                    .into_any_element()
            } else if self.page == crate::Page::Plugins {
                div()
                    .size_full()
                    .child(self.plugin_workspace.clone())
                    .into_any_element()
            } else if self.page == crate::Page::Environments {
                div()
                    .size_full()
                    .child(self.variables.clone())
                    .into_any_element()
            } else if let Some(editor) = &self.directory_settings {
                let presets = plugins::oauth_presets(&self.enabled_plugin_catalog(cx));
                editor.update(cx, |editor, cx| editor.set_auth_presets(presets, cx));
                div().size_full().child(editor.clone()).into_any_element()
            } else {
                self.workspace(cx)
            })
            .when(
                self.show_activity
                    && self.page != crate::Page::Vault
                    && self.shared_request_editor(self.active).is_none()
                    && self.page != crate::Page::Proxies
                    && self.page != crate::Page::Environments
                    && self.page != crate::Page::Plugins
                    && self.page != crate::Page::Mcp
                    && self.directory_settings.is_none(),
                |s| {
                    let snapshot = self.activity_snapshot();
                    self.activity_panel
                        .update(cx, |panel, _| panel.sync_snapshot(snapshot));
                    s.child(self.activity_panel.clone())
                },
            );
        let content = div()
            .size_full()
            .flex()
            .flex_col()
            .when_some(
                self.request_binding
                    .as_ref()
                    .and_then(|binding| binding.storage_error.clone())
                    .or_else(|| self.workspace.storage_error.clone()),
                |el, error| {
                    el.child(
                        div()
                            .p_2()
                            .text_color(rgb(self.theme(cx).tokens().danger))
                            .child(format!("SQLite 保存失败：{error}。修改尚未写入磁盘。")),
                    )
                },
            )
            .child(content);
        let maximum_sidebar_width =
            (f32::from(window.viewport_size().width) - 46. - 640.).clamp(180., 480.);
        let maximum_request_config_height =
            (f32::from(window.viewport_size().height) - 360.).max(110.);
        self.sidebar_width = self.sidebar_width.clamp(180., maximum_sidebar_width);
        let resize_handle = gpui_glint::components::ResizableDivider::horizontal(
            "sidebar-resize-handle",
        )
        .debug_selector("sidebar-resize-handle")
        .overlay(true)
        .thickness(6.)
        .dragging(self.sidebar_resize_start.is_some())
        .theme(self.theme(cx))
        .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.sidebar_resize_start = Some((event.position.x, this.sidebar_width));
            cx.notify();
        }));
        let shell = if self.request_binding.is_some() {
            content.into_any_element()
        } else {
            let sidebar_visible = !matches!(self.page, crate::Page::Vault | crate::Page::Plugins);
            let slots = gpui_glint::components::WorkspaceSlots {
                topbar: self.topbar(cx).into_any_element(),
                sidebar: if sidebar_visible {
                    self.sidebar(cx)
                } else {
                    div()
                }
                .into_any_element(),
                content: content.into_any_element(),
                status_bar: Some(self.workspace_status(cx)),
                sidebar_width: self.sidebar_width,
                sidebar_visible,
                sidebar_resize_handle: Some(resize_handle.into_any_element()),
                content_manages_islands: false,
                theme: self.theme(cx),
            };
            if let Some(shell) = &self.host_shell {
                shell(slots)
            } else {
                AppLayout::from_slots(slots)
                    .navigation_rail(self.rail(cx))
                    .navigation_rail_width(46.)
                    .into_any_element()
            }
        };
        let overlay = self
            .commands
            .update(cx, |commands, cx| commands.overlay(cx));
        div()
            .key_context("ApiWorkbench")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .text_size(px(12.))
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, _, cx| {
                    if let Some((start, width)) = this.sidebar_resize_start {
                        if event.dragging() {
                            this.sidebar_width = (width + f32::from(event.position.x - start))
                                .clamp(180., maximum_sidebar_width);
                        } else {
                            this.sidebar_resize_start = None;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    } else if let Some((start, height)) = this.request_resize_start {
                        if event.dragging() {
                            this.request_config_height = Some(
                                (height + f32::from(event.position.y - start))
                                    .clamp(110., maximum_request_config_height),
                            );
                        } else {
                            this.request_resize_start = None;
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sidebar_resize_start.take().is_some() {
                        cx.notify();
                    }
                    if this.request_resize_start.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sidebar_resize_start.take().is_some() {
                        cx.notify();
                    }
                    if this.request_resize_start.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &SendRequest, _, cx| {
                if this.page == crate::Page::Vault {
                    cx.stop_propagation();
                    return;
                }
                if this.request_binding.is_some() {
                    cx.stop_propagation();
                }
                if this.workspaces.read(cx).is_open()
                    || this.workspace_transfer.read(cx).is_open()
                    || this.group_edit.is_some()
                    || this.duplicate_version.is_some()
                {
                    return;
                }
                if this.page != crate::Page::Mcp
                    && this.page != crate::Page::Plugins
                    && this.page != crate::Page::Environments
                    && this.directory_settings.is_none()
                {
                    if this.ws.read(cx).connected {
                        this.send_websocket_message(cx);
                    } else {
                        this.send(cx);
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &SaveRequest, _, cx| {
                if this.page == crate::Page::Vault {
                    cx.stop_propagation();
                    return;
                }
                if this.request_binding.is_some() {
                    cx.stop_propagation();
                }
                if this.workspaces.read(cx).is_open()
                    || this.workspace_transfer.read(cx).is_open()
                    || this.group_edit.is_some()
                    || this.duplicate_version.is_some()
                {
                    return;
                }
                if this.page == crate::Page::Plugins || this.page == crate::Page::Mcp {
                    return;
                } else if this.page == crate::Page::Environments {
                    this.save_environment_variables(cx);
                } else if let Some(editor) = this.directory_settings.clone() {
                    editor.update(cx, |editor, cx| editor.save(cx));
                } else {
                    this.save(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SearchResponse, window, cx| {
                if this.page == crate::Page::Vault {
                    cx.stop_propagation();
                    return;
                }
                if this.request_binding.is_some() {
                    cx.stop_propagation();
                }
                if this.group_edit.is_none()
                    && !this.workspaces.read(cx).is_open()
                    && !this.workspace_transfer.read(cx).is_open()
                    && this.page != crate::Page::Mcp
                    && this.page != crate::Page::Plugins
                    && this.page != crate::Page::Environments
                    && this.response_data.is_some()
                {
                    this.response_tab = 0;
                    if !this.show_response_search {
                        this.toggle_response_search(window, cx);
                    } else {
                        window.focus(&this.response_search.focus_handle(cx), cx);
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &SearchCommands, w, cx| {
                if this.request_binding.is_some() {
                    // An embedded shared editor uses the main window's workspace
                    // commands; standalone request windows keep their local palette.
                    if w.window_handle()
                        .downcast::<request_window::RequestWindow>()
                        .is_none()
                    {
                        cx.propagate();
                        return;
                    }
                    cx.stop_propagation();
                }
                if this.group_edit.is_none()
                    && !this.workspaces.read(cx).is_open()
                    && !this.workspace_transfer.read(cx).is_open()
                    && !this.curl.read(cx).is_open()
                {
                    this.open_commands(w, cx);
                }
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.workspace_transfer.read(cx).is_open() {
                    if event.keystroke.key == "escape" && this.workspace_transfer_task.is_none() {
                        this.workspace_transfer
                            .update(cx, |dialog, cx| dialog.close(cx));
                        window.focus(&this.focus, cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                    return;
                }
                if this.workspaces.read(cx).is_open() {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.workspaces.update(cx, |dialog, cx| dialog.close(cx));
                            window.focus(&this.focus, cx);
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "enter" if this.workspaces.read(cx).is_name_focused(window, cx) => {
                            this.workspaces
                                .update(cx, |dialog, cx| dialog.trigger_submit(cx));
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                    return;
                }
                if this.curl.read(cx).is_open() {
                    if event.keystroke.key == "escape" {
                        this.curl.update(cx, |dialog, cx| dialog.close(cx));
                        window.focus(&this.focus, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                    return;
                }
                if event.keystroke.key == "escape" && this.tab_menu.is_some() {
                    this.tab_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.pair_delete.is_some() {
                    this.pair_delete = None;
                    this.sync_pair_tables(cx);
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape"
                    && this
                        .activity_panel
                        .update(cx, |panel, cx| panel.dismiss_history_delete(cx))
                {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape"
                    && (this.json_pick.is_some()
                        || this.json_menu.is_some()
                        || this.response_header_menu.is_some())
                {
                    this.cancel_json_pick(cx);
                    this.json_menu = None;
                    this.response_header_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape"
                    && this.update.update(cx, |panel, cx| panel.dismiss_details(cx))
                {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.request_menu.is_some() {
                    this.request_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.tree_delete.is_some() {
                    this.tree_delete = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.tree_menu.is_some() {
                    this.tree_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.tree_context_menu.is_some() {
                    this.tree_context_menu = None;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if event.keystroke.key == "escape" && this.mcp_history.read(cx).show_sources_dialog() {
                    this.mcp_history
                        .update(cx, |view, cx| view.close_sources_dialog(cx));
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if this.show_collection_menu {
                    match event.keystroke.key.as_str() {
                        "escape" => {
                            this.show_collection_menu = false;
                            cx.stop_propagation();
                            cx.notify();
                        }
                        "enter" => {
                            this.edit_collection(window, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }
            }))
            .child(shell)
            .child(self.toasts.clone())
            .children(overlay)
            .children(self.tab_context_menu(cx))
            .children(self.tree_context_menu_view(cx))
            .child(self.curl.clone())
            .when(self.workspaces.read(cx).is_open(), |root| {
                root.child(self.workspaces.clone())
            })
            .when(self.workspace_transfer.read(cx).is_open(), |root| {
                root.child(self.workspace_transfer.clone())
            })
            .children(self.group_dialog(cx))
            .children(self.duplicate_version_dialog(cx))
    }
}
