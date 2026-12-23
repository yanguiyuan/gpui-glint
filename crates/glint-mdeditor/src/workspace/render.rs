use super::*;

impl Render for MarkdownWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((title, content)) = self.pending_agent_send.take()
            && let Some(handler) = self.send_to_agent.clone()
        {
            window.defer(cx, move |window, cx| handler(title, content, window, cx));
        }
        self.toasts
            .update(cx, |host, cx| host.set_theme(self.theme, cx));
        let p = self.theme.palette();
        let active_doc = self.documents.iter().find(|d| Some(d.id) == self.active);
        let title = active_doc
            .map(|d| storage::title(&d.path))
            .unwrap_or_else(|| "文档工作区".into());
        window.set_window_title(&format!("{title} — Glint Markdown"));
        let editor_mode = active_doc.map(|d| d.mode).unwrap_or_default();
        let visual_mode = editor_mode == EditorMode::Visual;
        let preview = active_doc.is_some_and(|d| d.editor.read(cx).is_preview());
        let active_path = active_doc.map(|d| d.path.clone());
        let has_document = active_path.is_some();
        let can_send = self.send_to_agent.is_some();
        let mut workspace_group = DropdownGroup::new("工作区")
            .item(DropdownItem::new("新建文档").icon(Icon::Plus))
            .item(DropdownItem::new("打开 Markdown…").icon(Icon::Folders))
            .item(DropdownItem::new("导入副本到工作区…").icon(Icon::Upload))
            .item(DropdownItem::new("打开文档库").icon(Icon::FolderOpen));
        if self.register_default_app.is_some() {
            workspace_group =
                workspace_group.item(DropdownItem::new("设为 .md 默认打开方式").icon(Icon::Settings));
        }
        let mut groups = vec![workspace_group];
        if has_document {
            groups.push(
                DropdownGroup::new("当前文档")
                    .item(DropdownItem::new("保存").icon(Icon::CheckCircle))
                    .item(DropdownItem::new("从磁盘重新加载").icon(Icon::Refresh))
                    .item(DropdownItem::new("复制 Markdown").icon(Icon::Copy))
                    .item(DropdownItem::new("导出 Markdown…").icon(Icon::Download))
                    .item(DropdownItem::new("导出为 HTML…").icon(Icon::Download))
                    .item(DropdownItem::new("关闭文档").icon(Icon::Close)),
            );
            if visual_mode {
                groups.push(
                    DropdownGroup::new("编辑")
                        .item(DropdownItem::new("撤销").icon(Icon::ArrowLeft))
                        .item(DropdownItem::new("重做").icon(Icon::ChevronRight))
                        .item(DropdownItem::new("完成编辑").icon(Icon::CheckCircle))
                        .item(
                            DropdownItem::new(if preview { "返回编辑" } else { "预览" })
                                .icon(Icon::Eye),
                        ),
                );
            }
        }
        self.more_menu
            .update(cx, |menu, cx| menu.set_groups(groups, cx));
        let workspace = cx.entity();
        let hosted = self.shell.is_some();
        let mut topbar = div()
            .size_full()
            .pl(px(if hosted {
                0.
            } else if cfg!(target_os = "macos") {
                84.
            } else {
                16.
            }))
            .pr_4()
            .flex()
            .items_center()
            .gap_3()
            .text_size(px(12.))
            .text_color(rgb(p.text_muted));
        if !hosted {
            topbar = topbar
                .child(div().size(px(8.)).rounded(px(3.)).bg(rgb(p.accent)))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child("GLINT MARKDOWN"),
                );
        }
        let external_active = active_doc.is_some_and(|doc| !doc.path.starts_with(&self.root));
        let location_label = if external_active {
            active_doc
                .map(|doc| display_path(&doc.path))
                .unwrap_or_default()
        } else {
            "本机工作区".to_owned()
        };
        let reveal_target = if external_active {
            active_path.clone().unwrap_or_else(|| self.root.clone())
        } else {
            self.root.clone()
        };
        let reveal_tooltip = if external_active {
            let path_text = active_doc
                .map(|doc| display_path(&doc.path))
                .unwrap_or_default();
            if cfg!(target_os = "macos") {
                format!("在访达中显示：{path_text}")
            } else if cfg!(target_os = "windows") {
                format!("在文件资源管理器中显示：{path_text}")
            } else {
                format!("在文件管理器中显示：{path_text}")
            }
        } else if cfg!(target_os = "macos") {
            "在访达中显示本机工作区".to_owned()
        } else if cfg!(target_os = "windows") {
            "在文件资源管理器中显示本机工作区".to_owned()
        } else {
            "在文件管理器中显示本机工作区".to_owned()
        };
        let search_open = self.doc_search_open;
        let disk_conflict = active_doc.is_some_and(|d| d.disk_conflict);
        let active_id = active_doc.map(|d| d.id);
        let has_tabs = !self.documents.is_empty();
        let is_jb_dark = self.theme == ThemePreset::JetBrainsDark;
        let topbar = topbar
            .child(
                Tooltip::new(
                    div()
                        .id("markdown-toggle-sidebar")
                        .size(px(28.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar_visible = !this.sidebar_visible;
                            this.persist_session_async(cx);
                            cx.notify();
                        }))
                        .child(Icon::Sidebar.render(18.).text_color(rgb(p.text_muted))),
                    if self.sidebar_visible {
                        "收起文档列表"
                    } else {
                        "展开文档列表"
                    },
                )
                .theme(self.theme)
                .render(cx),
            )
            .child(
                Tooltip::new(
                    div()
                        .id("markdown-reveal-location")
                        .flex_shrink_0()
                        .when(has_tabs, |el| {
                            el.size(px(26.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.))
                                .child(Icon::FolderOpen.render(14.).text_color(rgb(p.text_muted)))
                        })
                        .when(!has_tabs, |el| {
                            el.min_w_0()
                                .max_w(px(240.))
                                .px_2()
                                .py_1()
                                .rounded(px(6.))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(location_label)
                        })
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.reveal_path(&reveal_target);
                        })),
                    reveal_tooltip,
                )
                .theme(self.theme)
                .render(cx),
            )
            .when(has_tabs, |bar| {
                let max_x = f32::from(self.tabs_scroll.max_offset().x).max(0.);
                let cur_x = f32::from(self.tabs_scroll.offset().x);
                let can_scroll_left = max_x > 1.0 && -cur_x > 1.0;
                let can_scroll_right = max_x > 1.0 && -cur_x < max_x - 1.0;
                let has_overflow = can_scroll_left || can_scroll_right;
                self.tabs_scroll_state.set((can_scroll_left, can_scroll_right));
                let weak_prepaint = cx.entity().downgrade();
                let tabs_scroll_for_prepaint = self.tabs_scroll.clone();
                bar.child(div().w(px(1.)).h(px(14.)).flex_shrink_0().bg(rgb(p.border)))
                    .when(can_scroll_left, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-prev")
                                    .debug_selector(|| "markdown-topbar-tabs-prev".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_tabs_by_step(1., cx);
                                    }))
                                    .child(
                                        Icon::ChevronRight
                                            .render(13.)
                                            .with_transformation(gpui::Transformation::rotate(
                                                gpui::percentage(0.5),
                                            )),
                                    ),
                                "向左滚动标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        div()
                            .id("markdown-topbar-tabs")
                            .debug_selector(|| "markdown-topbar-tabs".into())
                            .track_scroll(&self.tabs_scroll)
                            .flex()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .flex_shrink_1()
                            .overflow_x_scroll()
                            .on_scroll_wheel(cx.listener(
                                |this, event: &gpui::ScrollWheelEvent, _, cx| {
                                    let max_x =
                                        f32::from(this.tabs_scroll.max_offset().x).max(0.);
                                    if max_x <= 1.0 {
                                        return;
                                    }
                                    let delta = event.delta.pixel_delta(px(28.));
                                    this.tabs_scroll_anim = None;
                                    if delta.x.abs() <= px(0.01) && delta.y.abs() > px(0.01) {
                                        let cur_x = f32::from(this.tabs_scroll.offset().x);
                                        let next_x =
                                            (cur_x + f32::from(delta.y)).clamp(-max_x, 0.);
                                        this.tabs_scroll
                                            .set_offset(gpui::point(px(next_x), px(0.)));
                                        cx.stop_propagation();
                                    }
                                    cx.notify();
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .on_children_prepainted(move |children, _, cx| {
                                let max_x = f32::from(tabs_scroll_for_prepaint.max_offset().x).max(0.);
                                let cur_x = f32::from(tabs_scroll_for_prepaint.offset().x);
                                let next_state = (
                                    max_x > 1.0 && -cur_x > 1.0,
                                    max_x > 1.0 && -cur_x < max_x - 1.0,
                                );
                                let viewport = tabs_scroll_for_prepaint.bounds();
                                let mut reveal_target: Option<f32> = None;
                                let mut needs_notify = false;
                                if let Some(entity) = weak_prepaint.upgrade() {
                                    let ws = entity.read(cx);
                                    if ws.tabs_scroll_state.get() != next_state {
                                        ws.tabs_scroll_state.set(next_state);
                                        needs_notify = true;
                                    }
                                    if let Some(target_id) = ws.pending_reveal_tab.take()
                                        && max_x > 1.0
                                        && let Some(idx) =
                                            ws.documents.iter().position(|d| d.id == target_id)
                                        && let Some(item) = children.get(idx)
                                    {
                                        if item.left() < viewport.left() {
                                            reveal_target = Some(
                                                (cur_x + f32::from(viewport.left() - item.left()) + 8.)
                                                    .clamp(-max_x, 0.),
                                            );
                                        } else if item.right() > viewport.right() {
                                            reveal_target = Some(
                                                (cur_x - f32::from(item.right() - viewport.right()) - 8.)
                                                    .clamp(-max_x, 0.),
                                            );
                                        }
                                    }
                                }
                                if let Some(target_x) = reveal_target {
                                    let weak = weak_prepaint.clone();
                                    cx.defer(move |cx| {
                                        let _ = weak.update(cx, |this, cx| {
                                            this.animate_tabs_scroll_to(target_x, cx);
                                        });
                                    });
                                } else if needs_notify {
                                    let weak = weak_prepaint.clone();
                                    cx.defer(move |cx| {
                                        let _ = weak.update(cx, |_, cx| cx.notify());
                                    });
                                }
                            })
                                    .children(self.documents.iter().enumerate().map(|(idx, doc)| {
                                let doc_id = doc.id;
                                let is_active = self.active == Some(doc_id);
                                let title = storage::title(&doc.path);
                                let path_tip = display_path(&doc.path);
                                let is_external = !doc.path.starts_with(&self.root);
                                let has_pending = doc.autosave.is_some() || doc.disk_conflict;
                                let tab = div()
                                    .id(("markdown-topbar-tab", doc_id))
                                    .debug_selector(move || format!("markdown-topbar-tab:{idx}"))
                                    .h(px(24.))
                                    .px_2()
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if is_active {
                                        if is_jb_dark {
                                            gpui::rgba(0xffffff14)
                                        } else {
                                            rgb(p.border).into()
                                        }
                                    } else {
                                        gpui::rgba(0x00000000)
                                    })
                                    .bg(if is_active {
                                        if is_jb_dark {
                                            gpui::rgba(0xffffff0c)
                                        } else {
                                            rgb(p.surface_subtle).into()
                                        }
                                    } else {
                                        gpui::rgba(0x00000000)
                                    })
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.activate_document(doc_id, cx);
                                    }))
                                    .on_mouse_down(
                                        gpui::MouseButton::Middle,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.tab_menu = None;
                                            this.close_document(doc_id, cx);
                                        }),
                                    )
                                    .on_mouse_down(
                                        gpui::MouseButton::Right,
                                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_menu = None;
                                            this.tab_menu = Some(TabMenu {
                                                doc_id,
                                                position: event.position,
                                            });
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::Text.render(12.).flex_shrink_0().text_color(rgb(
                                        if is_active {
                                            if is_external { p.accent } else { p.text }
                                        } else {
                                            p.text_muted
                                        },
                                    )))
                                    .child(
                                        div()
                                            .max_w(px(140.))
                                            .truncate()
                                            .text_size(px(11.5))
                                            .when(is_active, |d| {
                                                d.font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text))
                                            })
                                            .when(!is_active, |d| d.text_color(rgb(p.text_muted)))
                                            .child(title),
                                    )
                                    .when(has_pending, |row| {
                                        row.child(
                                            div()
                                                .size(px(5.))
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(rgb(self.theme.color(0xd97706))),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("markdown-topbar-tab-close", doc_id))
                                            .debug_selector(move || {
                                                format!("markdown-topbar-tab-close:{idx}")
                                            })
                                            .size(px(16.))
                                            .flex_shrink_0()
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(rgb(p.text_muted))
                                            .hover(|s| {
                                                s.bg(rgb(p.border)).text_color(rgb(p.text))
                                            })
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                |_, _, cx| cx.stop_propagation(),
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.close_document(doc_id, cx);
                                            }))
                                            .child(Icon::Close.render(10.)),
                                    );
                                Tooltip::new(tab, path_tip).theme(self.theme).render(cx)
                            })),
                            ),
                    )
                    .when(can_scroll_right, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-next")
                                    .debug_selector(|| "markdown-topbar-tabs-next".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.scroll_tabs_by_step(-1., cx);
                                    }))
                                    .child(Icon::ChevronRight.render(13.)),
                                "向右滚动标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .when(has_overflow, |bar| {
                        bar.child(
                            Tooltip::new(
                                div()
                                    .id("markdown-topbar-tabs-overflow")
                                    .debug_selector(|| "markdown-topbar-tabs-overflow".into())
                                    .size(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(5.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .text_color(rgb(p.text_muted))
                                    .hover(|s| {
                                        s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                    })
                                    .on_mouse_down(
                                        gpui::MouseButton::Left,
                                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            this.sidebar_menu = None;
                                            this.tab_menu = None;
                                            this.tabs_overflow_menu =
                                                if this.tabs_overflow_menu.is_some() {
                                                    None
                                                } else {
                                                    Some(gpui::point(
                                                        event.position.x,
                                                        event.position.y + px(14.),
                                                    ))
                                                };
                                            cx.notify();
                                        }),
                                    )
                                    .child(Icon::ChevronDown.render(12.)),
                                "查看全部已打开标签",
                            )
                            .theme(self.theme)
                            .render(cx),
                        )
                    })
                    .child(
                        Tooltip::new(
                            div()
                                .id("markdown-topbar-new-tab")
                                .debug_selector(|| "markdown-topbar-new-tab".into())
                                .size(px(24.))
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .text_color(rgb(p.text_muted))
                                .hover(|s| {
                                    s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text))
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_document(cx);
                                    this.focus_active_title(window, cx);
                                }))
                                .child(Icon::Plus.render(12.)),
                            "新建文档 · ⌘/Ctrl N",
                        )
                        .theme(self.theme)
                        .render(cx),
                    )
            })
            .child(gpui_glint::components::window_drag_region())
            .when(has_document, |bar| {
                bar.child(
                    Tooltip::new(
                        div()
                            .id("markdown-topbar-search")
                            .debug_selector(|| "markdown-topbar-search".into())
                            .size(px(28.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .cursor_pointer()
                            .when(search_open, |s| s.bg(rgb(p.surface_subtle)))
                            .hover(|style| style.bg(rgb(p.surface_subtle)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.doc_search_open {
                                    this.close_doc_search(window, cx);
                                } else {
                                    this.open_doc_search(window, cx);
                                }
                            }))
                            .child(Icon::Search.render(15.).text_color(rgb(if search_open {
                                p.accent
                            } else {
                                p.text_muted
                            }))),
                        "在文档中查找 · ⌘/Ctrl F",
                    )
                    .render(cx),
                )
                .when(visual_mode, |bar| {
                    bar.child(
                        Tooltip::new(
                            div()
                                .id("markdown-topbar-preview")
                                .debug_selector(|| "markdown-topbar-preview".into())
                                .size(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(7.))
                                .cursor_pointer()
                                .when(preview, |s| s.bg(rgb(p.surface_subtle)))
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(doc) =
                                        this.documents.iter().find(|d| Some(d.id) == this.active)
                                    {
                                        doc.editor.update(cx, |editor, cx| {
                                            editor.set_preview(!editor.is_preview(), cx)
                                        });
                                        cx.notify();
                                    }
                                }))
                                .child(Icon::Eye.render(15.).text_color(rgb(if preview {
                                    p.accent
                                } else {
                                    p.text_muted
                                }))),
                            if preview {
                                "返回编辑"
                            } else {
                                "只读预览"
                            },
                        )
                        .render(cx),
                    )
                })
                .child(
                    SegmentedControl::new([
                        SegmentOption::new("排版"),
                        SegmentOption::new("源码"),
                        SegmentOption::new("分屏"),
                    ])
                    .id("markdown-editor-mode")
                    .theme(self.theme)
                    .selected(editor_mode as usize)
                    .on_change(move |index, window, cx| {
                        let mode = match index {
                            1 => EditorMode::Source,
                            2 => EditorMode::Split,
                            _ => EditorMode::Visual,
                        };
                        workspace.update(cx, |this, cx| {
                            this.set_editor_mode_and_focus(mode, window, cx)
                        });
                    }),
                )
                .when(disk_conflict, |bar| {
                    bar.child(
                        Button::new("重新加载")
                            .icon(Icon::Refresh)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "markdown-reload-disk".into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(id) = active_id {
                                    this.reload_document(id, cx);
                                }
                            })),
                    )
                })
                .when(can_send, |bar| {
                    let send_path = active_path.clone();
                    bar.child(
                        Button::new("发给 Agent")
                            .icon(Icon::Sparkles)
                            .kind(ButtonKind::Tinted)
                            .size(ButtonSize::Small)
                            .theme(self.theme)
                            .render()
                            .debug_selector(|| "markdown-send-to-agent".into())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if let Some(path) = send_path.as_ref() {
                                    this.send_path_to_agent(path, window, cx);
                                }
                            })),
                    )
                })
            })
            .child(self.more_menu.clone());

        let query = self.search.read(cx).value().trim().to_lowercase();
        let dark = self.theme.is_dark();
        let mut list = div()
            .id("markdown-library-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_1();
        let mut matches = 0usize;
        let filter_matches = |path: &&PathBuf| match self.sidebar_filter {
            1 => path.starts_with(&self.root),
            2 => !path.starts_with(&self.root),
            _ => true,
        };
        let mut visible_paths: Vec<&PathBuf> = self
            .pinned
            .iter()
            .filter(|path| self.recent.contains(path) && filter_matches(path))
            .collect();
        visible_paths.extend(
            self.recent
                .iter()
                .filter(|path| filter_matches(path) && !self.pinned.contains(path)),
        );
        let now = SystemTime::now();
        for path in visible_paths {
            let name = storage::title(path);
            let open_doc = self.documents.iter().find(|d| &d.path == path);
            let content_matches = !query.is_empty()
                && open_doc
                    .map(|d| d.markdown.to_lowercase().contains(&query))
                    .unwrap_or_else(|| self.search_matches.contains(path));
            if !query.is_empty() && !name.to_lowercase().contains(&query) && !content_matches {
                continue;
            }
            matches += 1;
            let selected = open_doc.is_some_and(|d| Some(d.id) == self.active);
            let is_external = !path.starts_with(&self.root);
            let is_pinned = self.pinned.iter().any(|p| p == path);
            let menu_open = self
                .sidebar_menu
                .as_ref()
                .is_some_and(|menu| &menu.path == path);
            let time_label = self
                .modified
                .get(path)
                .map(|time| format_relative_time(*time, now));
            let subtitle = match (is_external, time_label) {
                (true, Some(time)) => format!("外部 · {time}"),
                (true, None) => "外部".to_owned(),
                (false, Some(time)) => time,
                (false, None) => "工作区".to_owned(),
            };
            let group_name = gpui::SharedString::from(format!("library-doc:{matches}"));
            let path = path.clone();
            let right_path = path.clone();
            let more_path = path.clone();
            let more_name = name.clone();
            list = list.child(
                div()
                    .id(("library-document", matches))
                    .group(group_name.clone())
                    .debug_selector({
                        let title = name.clone();
                        move || format!("library-document:{title}")
                    })
                    .w_full()
                    .px_3()
                    .py(px(7.))
                    .rounded(px(7.))
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .cursor_pointer()
                    .bg(if dark {
                        rgba(if selected { 0xffffff26 } else { 0x00000000 })
                    } else {
                        rgb(if selected { p.surface } else { p.panel })
                    })
                    .hover(move |s| {
                        s.bg(if dark {
                            rgba(0xffffff14)
                        } else {
                            rgb(p.surface_subtle)
                        })
                    })
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.sidebar_menu = Some(SidebarMenu {
                                path: right_path.clone(),
                                position: event.position,
                                confirm_delete: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.open_path(path.clone(), cx)))
                    .child(
                        if is_external {
                            Icon::External
                        } else {
                            Icon::Text
                        }
                        .render(14.)
                        .flex_shrink_0()
                        .text_color(rgb(if selected {
                            p.text
                        } else {
                            p.text_muted
                        })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(12.))
                                            .when(selected, |s| s.font_weight(FontWeight::MEDIUM))
                                            .text_color(rgb(if selected {
                                                p.text
                                            } else {
                                                p.text_muted
                                            }))
                                            .child(name),
                                    )
                                    .when(is_pinned, |row| {
                                        row.child(
                                            Icon::Star
                                                .render(10.)
                                                .flex_shrink_0()
                                                .text_color(rgb(p.accent)),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(rgb(p.text_muted))
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .id(("library-document-more", matches))
                            .debug_selector(move || format!("library-document-more:{more_name}"))
                            .size(px(22.))
                            .flex_shrink_0()
                            .rounded(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .opacity(if menu_open { 1. } else { 0. })
                            .group_hover(group_name, |s| s.opacity(1.))
                            .hover(|s| s.bg(rgb(p.surface_subtle)))
                            .on_mouse_down(
                                gpui::MouseButton::Left,
                                cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    this.sidebar_menu = Some(SidebarMenu {
                                        path: more_path.clone(),
                                        position: event.position,
                                        confirm_delete: false,
                                    });
                                    cx.notify();
                                }),
                            )
                            .child(Icon::More.render(13.).text_color(rgb(p.text_muted))),
                    ),
            );
        }
        if matches == 0 {
            list = list.child(
                div()
                    .p_3()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .child("没有匹配的文档"),
            );
        }
        let sidebar = div()
            .id("markdown-sidebar-root")
            .debug_selector(|| "markdown-sidebar-root".into())
            .size_full()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .bg(if dark {
                rgba(self.theme.panel_material())
            } else {
                rgb(p.panel)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("文档")
                    .child(
                        Tooltip::new(
                            IconButton::new(Icon::Plus, "新建文档")
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.create_document(cx);
                                    this.focus_active_title(window, cx);
                                })),
                            "新建文档 · ⌘/Ctrl N",
                        )
                        .render(cx),
                    ),
            )
            .child(
                SearchInput::new("搜索文档")
                    .theme(self.theme)
                    .control(self.search.clone())
                    .render()
                    .w_full(),
            )
            .child({
                let visible = self
                    .recent
                    .iter()
                    .filter(|path| match self.sidebar_filter {
                        1 => path.starts_with(&self.root),
                        2 => !path.starts_with(&self.root),
                        _ => true,
                    })
                    .count();
                let workspace_entity = cx.entity();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.))
                            .text_color(rgb(p.text_muted))
                            .child(format!("最近 · {visible}")),
                    )
                    .child(
                        SegmentedControl::new([
                            SegmentOption::new("全部"),
                            SegmentOption::new("工作区"),
                            SegmentOption::new("外部"),
                        ])
                        .id("markdown-sidebar-filter")
                        .compact()
                        .theme(self.theme)
                        .selected(self.sidebar_filter)
                        .on_change(move |index, _, cx| {
                            workspace_entity.update(cx, |this, cx| {
                                this.sidebar_filter = index;
                                this.persist_session_async(cx);
                                cx.notify();
                            });
                        })
                        .render()
                        .debug_selector(|| "markdown-sidebar-filter".into()),
                    )
            })
            .child(list)
            .child(
                Button::new("打开 Markdown…")
                    .kind(ButtonKind::Glass)
                    .size(ButtonSize::Small)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.open_local_documents(cx))),
            );

        let mut content = div().relative().size_full().min_w_0();
        let status_bar;
        if let Some(doc) = self.documents.iter().find(|d| Some(d.id) == self.active) {
            let progress_ratio = match doc.mode {
                EditorMode::Visual => doc.editor.read(cx).scroll_ratio_y(),
                EditorMode::Source | EditorMode::Split => doc.source.read(cx).scroll_ratio_y(),
            };
            let progress_suffix = if progress_ratio > 0.005 {
                format!("  ·  {}%", (progress_ratio * 100.0).round() as u32)
            } else {
                String::new()
            };
            let summary = if doc.mode == EditorMode::Visual {
                let editor = doc.editor.read(cx);
                format!(
                    "{} 个块  ·  {} 字符{progress_suffix}",
                    editor.blocks().len(),
                    editor.character_count()
                )
            } else {
                format!(
                    "{} 行  ·  {} 字符{progress_suffix}",
                    doc.line_count, doc.char_count
                )
            };
            let doc_path_str = doc.path.to_string_lossy().into_owned();
            self.status_breadcrumb.update(cx, |breadcrumb, cx| {
                breadcrumb.set_path(doc_path_str, true, cx);
            });
            let left_status = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(self.status_breadcrumb.clone())
                .when(!self.notice.is_empty(), |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(self.theme.tokens().text_muted))
                            .child(format!("·  {}", self.notice)),
                    )
                });
            status_bar = gpui_glint::components::WorkspaceStatusBar::new(
                left_status,
                div()
                    .min_w_0()
                    .truncate()
                    .child(format!("{summary}  ·  UTF-8  ·  Markdown")),
            );
            if doc.mode != EditorMode::Visual {
                let split_preview = (doc.mode == EditorMode::Split)
                    .then(|| doc.split_preview.clone())
                    .flatten();
                let split_ratio = self.split_ratio;
                let ws_for_split_width = cx.weak_entity();
                let split_divider = split_preview.is_some().then(|| {
                    ResizableDivider::horizontal("markdown-split-resize")
                        .debug_selector("markdown-split-resize")
                        .theme(self.theme)
                        .dragging(self.split_resize.is_some())
                        .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.split_ratio = 0.5;
                                this.split_resize = None;
                                this.persist_session_async(cx);
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            this.split_resize = Some((event.position.x, this.split_ratio));
                            cx.stop_propagation();
                        }))
                });
                content = content.child(
                    div()
                        .id("markdown-source-pane")
                        .debug_selector(|| "markdown-source-pane".into())
                        .size_full()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .bg(if dark {
                            rgba(0x00000000)
                        } else {
                            rgb(p.canvas)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .flex()
                                .on_children_prepainted(move |children, _, cx| {
                                    let total_w: f32 = children
                                        .iter()
                                        .map(|b| f32::from(b.size.width))
                                        .sum();
                                    if total_w > 10.0 {
                                        let _ = ws_for_split_width.read_with(cx, |this, _| {
                                            this.split_row_width.set(total_w);
                                        });
                                    }
                                })
                                .child(
                                    div()
                                        .id("markdown-source-editor")
                                        .debug_selector(|| "markdown-source-editor".into())
                                        .when(split_preview.is_some(), |el| {
                                            el.w(gpui::relative(split_ratio)).flex_shrink_0()
                                        })
                                        .when(split_preview.is_none(), |el| el.flex_1())
                                        .min_w_0()
                                        .h_full()
                                        .child(doc.source.clone()),
                                )
                                .when_some(split_preview, |row, preview| {
                                    row.children(split_divider).child(
                                        div()
                                            .id("markdown-split-preview")
                                            .debug_selector(|| "markdown-split-preview".into())
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .overflow_hidden()
                                            .px_5()
                                            .py_4()
                                            .bg(if dark {
                                                rgba(self.theme.panel_material())
                                            } else {
                                                rgb(p.surface)
                                            })
                                            .child(preview),
                                    )
                                }),
                        ),
                );
            } else {
                content = content.child(
                    div()
                        .size_full()
                        .overflow_hidden()
                        .child(doc.editor.clone()),
                );
            }
            if self.doc_search_open {
                let status = self.doc_search_match.map_or_else(
                    || "无匹配".to_owned(),
                    |(index, count)| format!("{} / {count}", index + 1),
                );
                let has_query = !self.doc_search.read(cx).value().is_empty();
                content = content.child(
                    div()
                        .debug_selector(|| "markdown-doc-search-bar".into())
                        .absolute()
                        .top(px(12.))
                        .right(px(16.))
                        .px_2()
                        .py_1()
                        .rounded(px(10.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .shadow_md()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .id("markdown-doc-search-input")
                                .w(px(200.))
                                .h(px(28.))
                                .on_key_down(cx.listener(
                                    |this, event: &gpui::KeyDownEvent, window, cx| {
                                        if event.keystroke.key == "escape" {
                                            this.close_doc_search(window, cx);
                                            cx.stop_propagation();
                                        } else if event.keystroke.key == "enter" {
                                            this.step_doc_search(
                                                event.keystroke.modifiers.shift,
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .child(self.doc_search.clone()),
                        )
                        .when(has_query, |bar| {
                            bar.child(
                                div()
                                    .px_1()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text_muted))
                                    .child(status),
                            )
                        })
                        .when(self.doc_search_match.is_some(), |bar| {
                            bar.children(
                                [
                                    (Icon::ChevronUp, "上一个匹配", true),
                                    (Icon::ChevronDown, "下一个匹配", false),
                                ]
                                .map(|(icon, label, previous)| {
                                    IconButton::new(icon, label)
                                        .plain()
                                        .theme(self.theme)
                                        .render()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.step_doc_search(previous, cx)
                                        }))
                                }),
                            )
                        })
                        .child(
                            IconButton::new(Icon::Close, "关闭搜索")
                                .plain()
                                .theme(self.theme)
                                .render()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_doc_search(window, cx);
                                })),
                        ),
                );
            }
        } else {
            status_bar = gpui_glint::components::WorkspaceStatusBar::text("Markdown", self.notice.clone());
            content = content.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .text_color(rgb(p.text_muted))
                    .child(Icon::Text.render(32.))
                    .child(
                        div()
                            .text_size(px(24.))
                            .text_color(rgb(p.text))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("下一篇，从这里开始"),
                    )
                    .child("新建一篇文档，或从左侧打开已有 Markdown。")
                    .child(Button::new("新建文档").theme(self.theme).render().on_click(
                        cx.listener(|this, _, window, cx| {
                            this.create_document(cx);
                            this.focus_active_title(window, cx);
                        }),
                    )),
            );
        }
        let resize_handle = ResizableDivider::horizontal("markdown-sidebar-resize")
            .debug_selector("markdown-sidebar-resize")
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }));
        div()
            .relative()
            .size_full()
            .track_focus(&self.focus)
            .key_context("MarkdownWorkspace")
            .drag_over::<gpui::ExternalPaths>(move |style, _, _, _| {
                style.border_2().border_color(rgb(p.accent))
            })
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                this.open_dropped_paths(paths.paths(), cx);
            }))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    if event.dragging() {
                        this.sidebar_width = (start_w + f32::from(event.position.x - start_x))
                            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    } else {
                        this.sidebar_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                } else if let Some((start_x, start_ratio)) = this.split_resize {
                    if event.dragging() {
                        let total_w = this.split_row_width.get().max(200.0);
                        let delta = f32::from(event.position.x - start_x) / total_w;
                        this.split_ratio = (start_ratio + delta).clamp(0.25, 0.75);
                    } else {
                        this.split_resize = None;
                    }
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.sidebar_resize.take().is_some() || this.split_resize.take().is_some() {
                        this.persist_session_async(cx);
                    }
                }),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.sidebar_menu = None;
                    this.tab_menu = None;
                    this.tabs_overflow_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }),
            )
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    this.sidebar_menu = None;
                    this.tab_menu = None;
                    this.tabs_overflow_menu = None;
                    this.more_menu.update(cx, |menu, cx| {
                        menu.close();
                        cx.notify();
                    });
                }
            }))
            .on_action(cx.listener(|this, _: &NewDocument, window, cx| {
                this.create_document(cx);
                this.focus_active_title(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenDocument, _, cx| this.open_local_documents(cx)))
            .on_action(cx.listener(|this, _: &SaveDocument, _, cx| {
                if let Some(id) = this.active {
                    this.save(id);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseDocument, _, cx| {
                if let Some(id) = this.active {
                    this.close_document(id, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FindInDocument, window, cx| {
                this.open_doc_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &JumpToHeading, window, cx| {
                if let Some(doc) = this.documents.iter().find(|d| Some(d.id) == this.active) {
                    if doc.mode == EditorMode::Split
                        && let Some(preview) = &doc.split_preview
                    {
                        preview.update(cx, |ed, cx| ed.open_toc_filter(window, cx));
                    } else {
                        doc.editor
                            .update(cx, |ed, cx| ed.open_toc_filter(window, cx));
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceMode, window, cx| {
                this.toggle_source_mode(window, cx);
            }))
            .child(if let Some(shell) = &self.shell {
                shell(WorkspaceSlots {
                    topbar: topbar.into_any_element(),
                    sidebar: sidebar.into_any_element(),
                    status_bar: Some(status_bar),
                    sidebar_width: self.sidebar_width,
                    sidebar_visible: self.sidebar_visible,
                    sidebar_resize_handle: Some(resize_handle.into_any_element()),
                    content: content.into_any_element(),
                    content_manages_islands: false,
                    theme: self.theme,
                })
            } else {
                AppLayout::new(topbar, sidebar, content)
                    .status_bar(status_bar)
                    .sidebar_width(self.sidebar_width)
                    .sidebar_visible(self.sidebar_visible)
                    .sidebar_resize_handle(resize_handle)
                    .theme(self.theme)
                    .into_any_element()
            })
            .child(self.toasts.clone())
            .children(self.sidebar_context_menu(cx))
            .children(self.tab_context_menu(cx))
            .children(self.tabs_overflow_context_menu(cx))
    }
}

