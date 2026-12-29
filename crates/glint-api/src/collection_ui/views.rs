use super::*;

impl CollectionTreeSidebar {
    fn render_collection_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let owner = cx.entity().downgrade();
        let mut menu = div()
            .flex()
            .flex_col()
            .occlude()
            .child(
                MenuItem::new("create-request-collection", "创建集合")
                    .icon(Icon::Folders)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_collection_menu = false;
                        this.tree_menu = None;
                        cx.emit(CollectionTreeEvent::CreateCollection);
                        cx.notify();
                    })),
            )
            .child(
                MenuItem::new("import-curl-menu", "从 cURL 导入")
                    .icon(Icon::Download)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "open-curl-import".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_collection_menu = false;
                        this.tree_menu = None;
                        cx.emit(CollectionTreeEvent::OpenCurlImport);
                        cx.notify();
                    })),
            );
        for entry in &self.host.importers {
            let item_id = format!("import-collection-{}", entry.key);
            let title = entry.title.clone();
            let action = entry.clone();
            menu = menu.child(
                MenuItem::new(item_id, title)
                    .icon(Icon::Download)
                    .theme(theme)
                    .render()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_collection_menu = false;
                        this.tree_menu = None;
                        cx.emit(CollectionTreeEvent::ImportCollectionWithPlugin(
                            action.clone(),
                        ));
                        cx.notify();
                    })),
            );
        }
        div().child(
            DropdownMenu::new(
                "collection-actions-menu",
                IconButton::new(Icon::More, "更多集合操作")
                    .theme(theme)
                    .render()
                    .debug_selector(|| "collection-more".into()),
                menu,
            )
            .open(self.show_collection_menu)
            .width(180.)
            .theme(theme)
            .on_open_change(move |open, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.show_collection_menu = open;
                    cx.emit(CollectionTreeEvent::FocusRoot);
                    cx.notify();
                });
            })
            .render(),
        )
    }

    fn render_tree_item(
        &self,
        node: model::TreeNode,
        label: String,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> TreeListItem {
        let theme = gpui_glint::theme::active_theme(cx);
        let owner = cx.entity().downgrade();
        let drop_owner = owner.clone();
        let indicator = self
            .tree_drop
            .as_ref()
            .filter(|(target, _)| *target == node)
            .map(|(_, p)| *p)
            .filter(|_| cx.has_active_drag());
        TreeListItem::new(node_key(&node), label)
            .depth(depth)
            .theme(theme)
            .draggable(cx.entity_id())
            .drop_indicator(indicator)
            .on_drag_over(move |event: &TreeDrop, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(target) = this.node_from_key(&event.target) {
                        let next = Some((target, event.placement));
                        if next != this.tree_drop {
                            this.tree_drop = next;
                            cx.notify();
                        }
                    }
                });
            })
            .on_drop(move |event: &TreeDrop, _, cx| {
                let _ = drop_owner.update(cx, |this, cx| {
                    if let (Some(source), Some(target)) = (
                        this.node_from_key(&event.source),
                        this.node_from_key(&event.target),
                    ) {
                        this.tree_drop = None;
                        cx.emit(CollectionTreeEvent::DropNode {
                            source,
                            target,
                            placement: event.placement,
                        });
                    } else {
                        this.tree_drop = None;
                    }
                    cx.notify();
                });
            })
    }

    fn render_tree_row(&self, row: &CollectionTreeRow, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let node = row.node.clone();
        let key = node_key(&node);
        let debug_key = key.clone();
        let hovered = self.hovered_tree_row.as_deref() == Some(key.as_str());
        let mut item = self.render_tree_item(node.clone(), row.label.clone(), row.depth, cx);
        match node {
            model::TreeNode::Directory { collection, path } => {
                item = item.branch(row.expanded.unwrap_or(true)).selected(
                    self.host.current_collection == collection
                        && self.host.current_directory == path,
                );
                if path.is_empty() {
                    item = item.content(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(row.label.clone()),
                    );
                }
                if hovered
                    || self.tree_menu.as_ref() == Some(&(collection, path.clone()))
                    || self.tree_delete.as_ref()
                        == Some(&model::TreeNode::Directory {
                            collection,
                            path: path.clone(),
                        })
                {
                    item = item.trailing(self.render_directory_menu(collection, path.clone(), cx));
                }
                let right_path = path.clone();
                item.render()
                    .debug_selector(move || debug_key.clone())
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.emit(CollectionTreeEvent::ClearTabMenu);
                            this.tree_menu = None;
                            this.request_menu = None;
                            this.show_collection_menu = false;
                            this.tree_context_menu = Some((
                                event.position,
                                Some(model::TreeNode::Directory {
                                    collection,
                                    path: right_path.clone(),
                                }),
                            ));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            cx.emit(CollectionTreeEvent::FocusRoot);
                            cx.emit(CollectionTreeEvent::OpenDirectorySettings {
                                collection,
                                path: path.clone(),
                            });
                            return;
                        }
                        this.tree_menu = None;
                        this.tree_delete = None;
                        let key = (collection, path.clone());
                        if !this.collapsed_directories.remove(&key) {
                            this.collapsed_directories.insert(key);
                        }
                        cx.emit(CollectionTreeEvent::SelectDirectory {
                            collection,
                            path: path.clone(),
                        });
                        cx.notify();
                    }))
            }
            model::TreeNode::Request(index) => {
                let method = row.method.clone().unwrap_or_default();
                item = item.selected(index == self.host.active_request).content(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .w(px(34.))
                                .flex_shrink_0()
                                .text_size(px(9.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.color(method_color(&method))))
                                .child(method),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(row.label.clone()),
                        ),
                );
                if hovered
                    || self.request_menu == Some(index)
                    || self.tree_delete.as_ref() == Some(&model::TreeNode::Request(index))
                {
                    item = item.trailing(self.render_request_actions_menu(index, cx));
                }
                item.render()
                    .debug_selector(move || debug_key.clone())
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.emit(CollectionTreeEvent::ClearTabMenu);
                            this.tree_menu = None;
                            this.request_menu = None;
                            this.show_collection_menu = false;
                            this.tree_context_menu =
                                Some((event.position, Some(model::TreeNode::Request(index))));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |_this, _, _, cx| {
                        cx.emit(CollectionTreeEvent::SelectRequest(index));
                    }))
            }
        }
        .on_hover(cx.listener(move |this, hover, _, cx| {
            if *hover {
                this.hovered_tree_row = Some(key.clone());
            } else if this.hovered_tree_row.as_deref() == Some(key.as_str()) {
                this.hovered_tree_row = None;
            }
            cx.notify();
        }))
        .into_any_element()
    }

    fn render_directory_menu(
        &self,
        collection: usize,
        path: String,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = gpui_glint::theme::active_theme(cx);
        let target = model::TreeNode::Directory {
            collection,
            path: path.clone(),
        };
        if self.tree_delete.as_ref() == Some(&target) {
            return div().child(self.render_tree_delete_popover(
                target,
                IconButton::new(Icon::More, "目录操作")
                    .theme(theme)
                    .render()
                    .size(px(22.)),
                cx,
            ));
        }
        let p = theme.palette();
        let key = (collection, path.clone());
        let open = self.tree_menu.as_ref() == Some(&key);
        let toggle_key = key.clone();
        let debug_key = format!("directory-menu:{collection}:{path}");
        let mut trigger = div().relative().flex_shrink_0().child(
            IconButton::new(Icon::More, "目录操作")
                .theme(theme)
                .render()
                .id(format!("directory-menu:{collection}:{path}"))
                .debug_selector(move || debug_key.clone())
                .size(px(22.))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.tree_menu = if this.tree_menu.as_ref() == Some(&toggle_key) {
                        None
                    } else {
                        Some(toggle_key.clone())
                    };
                    this.tree_delete = None;
                    this.show_collection_menu = false;
                    cx.emit(CollectionTreeEvent::FocusRoot);
                    cx.notify();
                })),
        );
        if open {
            let mut menu = div()
                .p_1()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.panel))
                .shadow_md()
                .text_size(px(12.));
            for (action, icon, label) in [
                (0, Icon::Plus, "新建请求"),
                (1, Icon::Folder, "新建目录"),
                (
                    2,
                    Icon::Pencil,
                    if path.is_empty() {
                        "重命名集合"
                    } else {
                        "重命名目录"
                    },
                ),
                (3, Icon::Trash, "删除目录"),
                (4, Icon::Settings, "目录设置"),
                (5, Icon::Code, "集合变量"),
            ] {
                if path.is_empty() && action == 3 || !path.is_empty() && action == 5 {
                    continue;
                }
                let path = path.clone();
                let debug_key = format!("directory-menu-action:{collection}:{path}:{action}");
                menu = menu.child(
                    div()
                        .id(format!(
                            "directory-menu-action:{collection}:{path}:{action}"
                        ))
                        .debug_selector(move || debug_key.clone())
                        .h(px(32.))
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded(px(5.))
                        .cursor_pointer()
                        .when(action == 3, |item| item.text_color(rgb(theme.tokens().danger)))
                        .hover(|style| style.bg(rgb(p.surface_subtle)))
                        .child(icon.render(14.).flex_shrink_0())
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.tree_menu = None;
                            this.tree_context_menu = None;
                            if action == 3 {
                                this.tree_delete = Some(model::TreeNode::Directory {
                                    collection,
                                    path: path.clone(),
                                });
                            } else {
                                cx.emit(CollectionTreeEvent::DirectoryMenuAction {
                                    collection,
                                    path: path.clone(),
                                    action,
                                });
                            }
                            cx.notify();
                        })),
                );
            }
            let popup = div()
                .absolute()
                .top_0()
                .right_0()
                .w(px(168.))
                .pt(px(26.))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.tree_menu = None;
                    cx.notify();
                }))
                .child(menu);
            trigger = trigger.child(gpui::deferred(popup).with_priority(20));
        }
        trigger
    }

    fn render_request_actions_menu(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let trigger = IconButton::new(Icon::More, "请求操作")
            .theme(theme)
            .render()
            .size(px(20.))
            .debug_selector(move || format!("request-more:{index}").into());
        let target = model::TreeNode::Request(index);
        if self.tree_delete.as_ref() == Some(&target) {
            return self.render_tree_delete_popover(target, trigger, cx);
        }
        let menu = div()
            .child(
                MenuItem::new(format!("copy-request:{index}"), "复制请求")
                    .icon(Icon::Copy)
                    .theme(theme)
                    .render()
                    .debug_selector(move || format!("copy-request:{index}").into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.request_menu = None;
                        cx.emit(CollectionTreeEvent::DuplicateRequest(index));
                        cx.notify();
                    })),
            )
            .child(
                MenuItem::new(format!("delete-request:{index}"), "删除请求")
                    .icon(Icon::Trash)
                    .theme(theme)
                    .render()
                    .text_color(rgb(theme.tokens().danger))
                    .debug_selector(move || format!("delete-request:{index}").into())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.request_menu = None;
                        this.tree_delete = Some(model::TreeNode::Request(index));
                        cx.notify();
                    })),
            );
        let owner = cx.entity().downgrade();
        DropdownMenu::new(format!("request-actions:{index}"), trigger, menu)
            .open(self.request_menu == Some(index))
            .width(150.)
            .theme(theme)
            .on_open_change(move |open, _, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.request_menu = open.then_some(index);
                    if open {
                        this.tree_menu = None;
                        this.tree_delete = None;
                        this.show_collection_menu = false;
                    }
                    cx.emit(CollectionTreeEvent::FocusRoot);
                    cx.notify();
                });
            })
            .render()
            .into_any_element()
    }

    fn render_tree_delete_popover(
        &self,
        target: model::TreeNode,
        trigger: impl IntoElement,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let (title, description) = match &target {
            model::TreeNode::Request(index) => {
                let name = self
                    .host
                    .request_names
                    .get(*index)
                    .map(String::as_str)
                    .unwrap_or_default();
                (
                    format!("删除请求「{name}」？"),
                    "该请求及其版本、请求历史将一并删除。".to_owned(),
                )
            }
            model::TreeNode::Directory { path, .. } => (
                format!("删除目录「{}」？", path.rsplit('/').next().unwrap_or(path)),
                "目录及其子目录将被删除，其中的请求保留并移到上级目录。".to_owned(),
            ),
        };
        let confirm_target = target.clone();
        let owner = cx.entity().downgrade();
        let open = self.tree_delete.as_ref() == Some(&target);
        gpui_glint::components::ConfirmPopover::new(
            format!("tree-delete:{}", node_key(&target)),
            trigger,
            title,
        )
        .content_debug_selector("tree-delete-confirmation")
        .description(description)
        .cancel_debug_selector("cancel-tree-delete")
        .confirm_debug_selector("confirm-tree-delete")
        .theme(theme)
        .width(280.)
        .trigger_height(22.)
        .open(open)
        .on_open_change(move |open, _, cx| {
            let _ = owner.update(cx, |this, cx| {
                this.tree_delete = open.then(|| target.clone());
                this.tree_menu = None;
                cx.emit(CollectionTreeEvent::FocusRoot);
                cx.notify();
            });
        })
        .on_cancel(cx.listener(|this, _, _, cx| {
            this.tree_delete = None;
            cx.notify();
        }))
        .on_confirm(cx.listener(move |this, _, _, cx| {
            if this.tree_delete.as_ref() != Some(&confirm_target) {
                return;
            }
            this.tree_delete = None;
            match &confirm_target {
                model::TreeNode::Request(index) => {
                    cx.emit(CollectionTreeEvent::DeleteRequest(*index));
                }
                model::TreeNode::Directory { collection, path } => {
                    cx.emit(CollectionTreeEvent::DeleteDirectory {
                        collection: *collection,
                        path: path.clone(),
                    });
                }
            }
            cx.notify();
        }))
        .into_any_element()
    }

    /// 请求侧栏树右键菜单（节点操作 + 折叠全部 / 展开全部）。
    pub(crate) fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (position, target) = self.tree_context_menu.clone()?;
        let theme = gpui_glint::theme::active_theme(cx);
        let has_collections = self.host.has_collections;
        let all_collapsed = !has_collections || self.all_host_directories_collapsed();
        let all_expanded = !has_collections || self.collapsed_directories.is_empty();
        let weak_dismiss = cx.entity().downgrade();
        let mut menu =
            gpui_glint::components::ContextMenu::new("request-tree-context-menu", position)
                .width(180.)
                .theme(theme)
                .priority(50)
                .on_dismiss(move |_, cx| {
                    let _ = weak_dismiss.update(cx, |this, cx| {
                        if this.tree_context_menu.take().is_some() {
                            cx.notify();
                        }
                    });
                });
        match target {
            Some(model::TreeNode::Directory { collection, path }) => {
                for (action, icon, label) in [
                    (0, Icon::Plus, "新建请求"),
                    (1, Icon::Folder, "新建目录"),
                    (
                        2,
                        Icon::Pencil,
                        if path.is_empty() {
                            "重命名集合"
                        } else {
                            "重命名目录"
                        },
                    ),
                    (3, Icon::Trash, "删除目录"),
                    (4, Icon::Settings, "目录设置"),
                    (5, Icon::Code, "集合变量"),
                ] {
                    if path.is_empty() && action == 3 || !path.is_empty() && action == 5 {
                        continue;
                    }
                    let action_path = path.clone();
                    let selector = format!("tree-context-dir-action:{collection}:{path}:{action}");
                    let mut item = MenuItem::new(selector.clone(), label)
                        .icon(icon)
                        .theme(theme)
                        .render()
                        .debug_selector(move || selector.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tree_menu = None;
                            this.tree_context_menu = None;
                            if action == 3 {
                                this.tree_delete = Some(model::TreeNode::Directory {
                                    collection,
                                    path: action_path.clone(),
                                });
                            } else {
                                cx.emit(CollectionTreeEvent::DirectoryMenuAction {
                                    collection,
                                    path: action_path.clone(),
                                    action,
                                });
                            }
                            cx.notify();
                        }));
                    if action == 3 {
                        item = item.text_color(rgb(theme.tokens().danger));
                    }
                    menu = menu.child(item);
                }
            }
            Some(model::TreeNode::Request(index)) => {
                menu = menu
                    .child(
                        MenuItem::new(format!("tree-context-copy-request:{index}"), "复制请求")
                            .icon(Icon::Copy)
                            .theme(theme)
                            .render()
                            .debug_selector(move || {
                                format!("tree-context-copy-request:{index}").into()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_context_menu = None;
                                cx.emit(CollectionTreeEvent::DuplicateRequest(index));
                                cx.notify();
                            })),
                    )
                    .child(
                        MenuItem::new(format!("tree-context-delete-request:{index}"), "删除请求")
                            .icon(Icon::Trash)
                            .theme(theme)
                            .render()
                            .text_color(rgb(theme.tokens().danger))
                            .debug_selector(move || {
                                format!("tree-context-delete-request:{index}").into()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_context_menu = None;
                                this.tree_delete = Some(model::TreeNode::Request(index));
                                cx.notify();
                            })),
                    );
            }
            None => {
                menu = menu
                    .child(
                        MenuItem::new("tree-context-create-collection", "创建集合")
                            .icon(Icon::Folders)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "tree-context-create-collection".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tree_context_menu = None;
                                cx.emit(CollectionTreeEvent::CreateCollection);
                                cx.notify();
                            })),
                    )
                    .child(
                        MenuItem::new("tree-context-import-curl", "从 cURL 导入")
                            .icon(Icon::Download)
                            .theme(theme)
                            .render()
                            .debug_selector(|| "tree-context-import-curl".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tree_context_menu = None;
                                cx.emit(CollectionTreeEvent::OpenCurlImport);
                                cx.notify();
                            })),
                    );
                for entry in &self.host.importers {
                    let item_id = format!("tree-context-import-{}", entry.key);
                    let title = entry.title.clone();
                    let action = entry.clone();
                    menu = menu.child(
                        MenuItem::new(item_id, title)
                            .icon(Icon::Download)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_context_menu = None;
                                cx.emit(CollectionTreeEvent::ImportCollectionWithPlugin(
                                    action.clone(),
                                ));
                                cx.notify();
                            })),
                    );
                }
            }
        }
        menu = menu
            .child(gpui_glint::components::menu_separator(theme))
            .child(
                MenuItem::new("tree-collapse-all", "折叠全部")
                    .icon(Icon::Collapse)
                    .disabled(all_collapsed)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "tree-collapse-all".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.collapse_all_from_host(cx);
                    })),
            )
            .child(
                MenuItem::new("tree-expand-all", "展开全部")
                    .icon(Icon::Expand)
                    .disabled(all_expanded)
                    .theme(theme)
                    .render()
                    .debug_selector(|| "tree-expand-all".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expand_all(cx);
                    })),
            );
        Some(menu.render(cx))
    }
}

impl Render for CollectionTreeSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = gpui_glint::theme::active_theme(cx);
        let p = theme.palette();
        let mut tree = div()
            .id("request-tree")
            .debug_selector(|| "request-tree".into())
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .px_2()
            .pb_3()
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    cx.emit(CollectionTreeEvent::ClearTabMenu);
                    this.tree_menu = None;
                    this.request_menu = None;
                    this.show_collection_menu = false;
                    this.tree_context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        if self.host.rows.is_empty() {
            tree = tree.child(
                div()
                    .p_3()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if !self.host.has_collections {
                        "先创建一个集合，再添加请求或目录"
                    } else {
                        "没有匹配的集合、目录或请求"
                    }),
            );
        } else {
            let mut rows_col = div().w_full().flex().flex_col();
            for row in &self.host.rows {
                rows_col = rows_col.child(self.render_tree_row(row, cx));
            }
            tree = tree.child(rows_col);
        }
        let islands = theme.uses_floating_islands();
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!islands, |el| el.bg(rgb(p.panel)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .px_3()
                    .h(px(44.))
                    .gap_1()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("请求"))
                    .child(div().flex_1())
                    .child(
                        IconButton::new(Icon::Plus, "新建请求")
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(|_this, _, _, cx| {
                                cx.emit(CollectionTreeEvent::AddRequest);
                            })),
                    )
                    .child(self.render_collection_menu(cx)),
            )
            .child(
                div().px_3().pb_2().child(
                    SearchInput::new("筛选集合、目录或请求…")
                        .control(self.filter.clone())
                        .theme(theme)
                        .render()
                        .w_full()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-input".into()),
                ),
            )
            .child(tree)
    }
}
