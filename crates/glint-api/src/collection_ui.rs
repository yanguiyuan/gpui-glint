//! Collection sidebar, group editing, and collection/directory dialogs.

use super::*;

impl Workbench {
    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.page == crate::Page::Proxies {
            return div().size_full().child(self.proxy_sidebar.clone());
        }
        if self.page == crate::Page::Mcp {
            return div()
                .size_full()
                .child(self.mcp_history_sidebar.clone());
        }
        let p = self.theme(cx).palette();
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
                    this.tab_menu = None;
                    this.tree_menu = None;
                    this.request_menu = None;
                    this.show_collection_menu = false;
                    this.tree_context_menu = Some((event.position, None));
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        if self.page == crate::Page::Environments {
            return div().size_full().child(self.environment_sidebar.clone());
        }
        let list = model::tree_list(
            &self.workspace.collections,
            &self.workspace.entries,
            &self.collapsed_directories,
            self.filter.read(cx).value(),
        );
        if list.visible_rows().is_empty() {
            tree = tree.child(
                div()
                    .p_3()
                    .text_size(px(11.))
                    .text_color(rgb(p.text_muted))
                    .child(if self.workspace.collections.is_empty() {
                        "先创建一个集合，再添加请求或目录"
                    } else {
                        "没有匹配的集合、目录或请求"
                    }),
            );
        }
        tree = tree.child(list.render_with(|row| self.tree_row(model::tree_entry(row), cx)));
        let islands = self.theme(cx).uses_floating_islands();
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
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(
                        if self.page == crate::Page::Environments {
                            "环境变量"
                        } else {
                            "请求"
                        },
                    ))
                    .child(div().flex_1())
                    .child(
                        IconButton::new(Icon::Plus, "新建请求")
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| this.add_request(cx))),
                    )
                    .when(self.page != crate::Page::Environments, |header| {
                        header.child(self.collection_menu(cx))
                    }),
            )
            .child(
                div().px_3().pb_2().child(
                    SearchInput::new("筛选集合、目录或请求…")
                        .control(self.filter.clone())
                        .theme(self.theme(cx))
                        .render()
                        .w_full()
                        .min_w_0()
                        .debug_selector(|| "sidebar-search-input".into()),
                ),
            )
            .child(tree)
    }

    pub(super) fn collection_menu(&self, cx: &mut Context<Self>) -> gpui::Div {
        let owner = cx.entity().downgrade();
        let mut menu = div()
            .flex()
            .flex_col()
            .occlude()
            .child(
                MenuItem::new("create-request-collection", "创建集合")
                    .icon(Icon::Folders)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(|this, _, window, cx| this.edit_collection(window, cx))),
            )
            .child(
                MenuItem::new("import-curl-menu", "从 cURL 导入")
                    .icon(Icon::Download)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "open-curl-import".into())
                    .on_click(cx.listener(|this, _, _, cx| this.open_curl_import(cx))),
            );
        for entry in {
            let host = self.plugin_host.read(cx);
            plugins::collection_importers(host.catalog(), host.disabled())
        } {
            let item_id = format!("import-collection-{}", entry.key);
            let title = entry.title.clone();
            let action = entry.clone();
            menu = menu.child(
                MenuItem::new(item_id, title)
                    .icon(Icon::Download)
                    .theme(self.theme(cx))
                    .render()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.import_collection_with_plugin(action.clone(), cx);
                    })),
            );
        }
        div().child(
            DropdownMenu::new(
                "collection-actions-menu",
                IconButton::new(Icon::More, "更多集合操作")
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "collection-more".into()),
                menu,
            )
            .open(self.show_collection_menu)
            .width(180.)
            .theme(self.theme(cx))
            .on_open_change(move |open, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.show_collection_menu = open;
                    window.focus(&this.focus, cx);
                    cx.notify();
                });
            })
            .render(),
        )
    }

    pub(super) fn import_collection_with_plugin(
        &mut self,
        entry: plugins::CollectionImportEntry,
        cx: &mut Context<Self>,
    ) {
        self.show_collection_menu = false;
        self.tree_menu = None;
        let prompt = if entry.spec.extensions.is_empty() {
            format!("选择要导入的文件 · {}", entry.title)
        } else {
            let exts = entry
                .spec
                .extensions
                .iter()
                .map(|ext| format!(".{ext}"))
                .collect::<Vec<_>>()
                .join(" / ");
            format!("选择要导入的文件（{exts}）· {}", entry.title)
        };
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let plugin_settings = self.plugin_host.read(cx).settings().clone();
        let title = entry.title.clone();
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
                    .spawn(async move {
                        let meta = std::fs::metadata(&path)
                            .map_err(|e| format!("无法读取文件信息：{e}"))?;
                        if meta.len() > 8 * 1024 * 1024 {
                            return Err("导入文件不能超过 8 MiB".into());
                        }
                        let content = std::fs::read_to_string(&path)
                            .map_err(|e| format!("读取文件失败（需为 UTF-8 文本）：{e}"))?;
                        let file_name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("collection.json")
                            .to_owned();
                        plugins::run_collection_import(
                            &entry,
                            &file_name,
                            &content,
                            &plugin_settings,
                        )
                    })
                    .await
                    .map(Some)
            }
            .await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(imported)) => {
                    this.apply_imported_collection(imported, &title, cx);
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = format!("导入集合失败：{error}");
                    this.toasts.update(cx, |host, cx| {
                        host.push(
                            Toast::new("导入集合失败")
                                .kind(ToastKind::Error)
                                .description(error)
                                .duration(Some(std::time::Duration::from_secs(10))),
                            cx,
                        );
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_imported_collection(
        &mut self,
        imported: collection_import::ImportedCollection,
        source_title: &str,
        cx: &mut Context<Self>,
    ) {
        let collection_name = imported.unique_collection_name(&self.workspace.collections);
        let mut group =
            match RequestGroups::create_collection(&collection_name, &self.workspace.collections) {
                Ok(group) => group,
                Err(error) => {
                    self.notice = format!("导入集合失败：{error}");
                    cx.notify();
                    return;
                }
            };
        for folder in &imported.folders {
            collection_import::ensure_folder_path(&mut group, folder);
        }
        for req in &imported.requests {
            collection_import::ensure_folder_path(&mut group, &req.folder);
        }
        if !imported.variables.is_empty() {
            let env_index = self.selected_environment(cx);
            let env_name = self.environment_name(env_index).to_owned();
            let env = group.environments.entry(env_name).or_default();
            for var in &imported.variables {
                let name = var.key.trim();
                if name.is_empty() {
                    continue;
                }
                let existing_id = env.variables.iter().find(|v| v.name == name).map(|v| v.id);
                let _ = env.save(existing_id, name, &var.value, false);
            }
        }
        let collection_index = self.workspace.collections.len();
        self.workspace.collections.push(group);
        self.current_collection = collection_index;
        self.current_directory.clear();

        let mut first_index = None;
        let count = imported.requests.len();
        for req in &imported.requests {
            let folder = collection_import::normalize_folder_path(&req.folder);
            let draft = req.into_draft();
            if let Ok(index) = self.workspace.create_request(
                collection_index,
                &folder,
                &req.name,
                draft,
                Default::default(),
            ) {
                self.workspace.entries[index].request.versions[0].detail =
                    format!("通过「{source_title}」导入");
                self.current_versions.push(0);
                if first_index.is_none() {
                    first_index = Some(index);
                }
            }
        }
        if matches!(
            self.page,
            crate::Page::Plugins
                | crate::Page::Environments
                | crate::Page::Proxies
                | crate::Page::Mcp
        ) {
            self.page = crate::Page::Requests;
        }
        if let Some(first) = first_index {
            if first == 0 {
                self.load(&self.workspace.entries[0].request.draft.clone(), cx);
            }
            self.choose(first, cx);
        }
        self.sync_groups(cx);
        self.sync_commands(cx);
        self.workspace.storage_dirty = true;
        self.persist(cx);
        let mut summary = format!("已导入集合「{collection_name}」· {count} 个请求");
        if imported.converted_expressions > 0 {
            summary.push_str(&format!(
                " · 已自动转换 {} 处动态变量",
                imported.converted_expressions
            ));
        }
        if !imported.warnings.is_empty() {
            summary.push_str(&format!(
                " · {} 个请求含自定义脚本需手动配置前置/后置动作",
                imported.warnings.len()
            ));
        }
        let toast_desc = if imported.warnings.is_empty() {
            summary.clone()
        } else {
            let preview = imported
                .warnings
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            format!("{summary}\n{preview}")
        };
        self.notice = summary;
        self.toasts.update(cx, |host, cx| {
            host.push(
                Toast::new("集合导入完成")
                    .kind(ToastKind::Success)
                    .description(toast_desc)
                    .duration(Some(std::time::Duration::from_secs(
                        if imported.warnings.is_empty() { 6 } else { 10 },
                    ))),
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn edit_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.page, crate::Page::Proxies | crate::Page::Mcp) {
            self.page = crate::Page::Requests;
        }
        self.show_collection_menu = false;
        self.tree_menu = None;
        if matches!(self.page, crate::Page::Plugins | crate::Page::Environments) {
            self.page = crate::Page::Requests;
        }
        self.group_name
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.group_edit = Some(GroupEdit::CreateCollection);
        self.group_error = None;
        window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn edit_collection_name(
        &mut self,
        collection: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.workspace.collections.get(collection) else {
            return;
        };
        let old = target.collection.clone();
        if self.current_collection != collection {
            self.current_directory.clear();
        }
        self.current_collection = collection;
        if matches!(
            self.page,
            crate::Page::Proxies
                | crate::Page::Plugins
                | crate::Page::Environments
                | crate::Page::Mcp
        ) {
            self.page = crate::Page::Requests;
        }
        self.tree_menu = None;
        self.show_collection_menu = false;
        self.group_name
            .update(cx, |entry, cx| entry.set_value(old.clone(), cx));
        self.group_edit = Some(GroupEdit::RenameCollection(old));
        self.group_error = None;
        window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn sync_groups(&mut self, cx: &mut Context<Self>) {
        // Tree rows are derived directly from collections and requests at render time.
        if !self
            .workspace
            .collections
            .get(self.current_collection)
            .is_some_and(|c| c.contains(&self.current_directory))
        {
            self.current_directory.clear();
        }
        cx.notify();
    }

    pub(super) fn edit_directory(
        &mut self,
        collection: usize,
        parent: String,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.current_collection = collection;
        self.current_directory = parent.clone();
        self.group_name.update(cx, |entry, cx| {
            entry.set_value(
                name.as_deref()
                    .map(|path| path.rsplit('/').next().unwrap_or(path))
                    .unwrap_or(""),
                cx,
            )
        });
        self.group_edit = Some(match name {
            Some(path) => GroupEdit::Rename(path),
            None => GroupEdit::Create(parent),
        });
        self.group_error = None;
        window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn save_group(&mut self, cx: &mut Context<Self>) {
        self.directory_settings = None;
        let name = self.group_name.read(cx).value().to_owned();
        let result = match &self.group_edit {
            Some(GroupEdit::CreateEnvironment) => {
                let name = name.trim();
                if name.is_empty() {
                    Err("请输入环境名称".into())
                } else {
                    self.workspace.create_environment(name).map(|index| {
                        let snapshot = self.environment_snapshot(cx);
                        self.variables.update(cx, |view, cx| {
                            view.sync_snapshot(snapshot, cx);
                            view.select_editing_environment(index, false, cx);
                        });
                        let options = self.environment_select_options();
                        self.environment.update(cx, |select, cx| {
                            select.set_options(options, cx);
                        });
                    })
                }
            }
            Some(GroupEdit::CreateCollection) => {
                self.workspace.create_collection(&name).map(|index| {
                    self.current_collection = index;
                    self.current_directory.clear();
                    self.notice = format!("已创建集合 {}", name.trim());
                })
            }
            Some(GroupEdit::RenameCollection(old)) => self
                .workspace
                .collections
                .iter()
                .position(|collection| collection.collection == *old)
                .ok_or("集合不存在或已重命名，请重新选择".to_owned())
                .and_then(|index| self.workspace.rename_collection(index, &name))
                .map(|_| {
                    self.variables.update(cx, |view, cx| {
                        view.rename_editing_collection(old, name.trim(), cx);
                    });
                    self.notice = format!("已重命名集合为 {}", name.trim());
                }),
            Some(GroupEdit::Create(parent)) => self
                .workspace
                .create_directory(self.current_collection, parent, &name)
                .map(|path| {
                    let node = model::TreeNode::Directory {
                        collection: self.current_collection,
                        path: path.clone(),
                    };
                    let target = model::TreeNode::Directory {
                        collection: self.current_collection,
                        path: parent.clone(),
                    };
                    let _ = model::move_node(
                        &mut self.workspace.collections,
                        &mut self.workspace.entries,
                        &node,
                        &target,
                        model::Placement::Inside,
                    );
                    self.current_directory = path.clone();
                    self.collapsed_directories
                        .remove(&(self.current_collection, path));
                    let mut path = parent.as_str();
                    loop {
                        self.collapsed_directories
                            .remove(&(self.current_collection, path.to_owned()));
                        if path.is_empty() {
                            break;
                        }
                        path = RequestGroups::parent(path);
                    }
                }),
            Some(GroupEdit::Rename(old)) => {
                let parent = RequestGroups::parent(old);
                let new = if parent.is_empty() {
                    name.trim().to_owned()
                } else {
                    format!("{parent}/{}", name.trim())
                };
                self.workspace
                    .rename_directory(self.current_collection, old, &name)
                    .map(|_| {
                        let prefix = format!("{old}/");
                        self.collapsed_directories = self
                            .collapsed_directories
                            .iter()
                            .map(|(collection, path)| {
                                if *collection == self.current_collection
                                    && (path == old || path.starts_with(&prefix))
                                {
                                    (*collection, format!("{new}{}", &path[old.len()..]))
                                } else {
                                    (*collection, path.clone())
                                }
                            })
                            .collect();
                        self.current_directory = new;
                    })
            }
            None => return,
        };
        match result {
            Ok(()) => {
                self.workspace.storage_dirty = true;
                self.sync_groups(cx);
                self.sync_commands(cx);
                self.group_edit = None;
                self.group_error = None;
                self.filter.update(cx, |entry, cx| entry.set_value("", cx));
            }
            Err(error) => self.group_error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn collapse_all_directories(&mut self, cx: &mut Context<Self>) {
        for (collection, group) in self.workspace.collections.iter().enumerate() {
            self.collapsed_directories
                .insert((collection, String::new()));
            for path in &group.names {
                self.collapsed_directories
                    .insert((collection, path.clone()));
            }
        }
        self.tree_context_menu = None;
        cx.notify();
    }

    pub(super) fn expand_all_directories(&mut self, cx: &mut Context<Self>) {
        self.collapsed_directories.clear();
        self.tree_context_menu = None;
        cx.notify();
    }

    fn all_directories_collapsed(&self) -> bool {
        self.workspace
            .collections
            .iter()
            .enumerate()
            .all(|(collection, group)| {
                self.collapsed_directories
                    .contains(&(collection, String::new()))
                    && group
                        .names
                        .iter()
                        .all(|path| self.collapsed_directories.contains(&(collection, path.clone())))
            })
    }

    /// 请求侧栏树右键菜单（节点操作 + 折叠全部 / 展开全部）。
    pub(super) fn tree_context_menu_view(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let (position, target) = self.tree_context_menu.clone()?;
        let has_collections = !self.workspace.collections.is_empty();
        let all_collapsed = !has_collections || self.all_directories_collapsed();
        let all_expanded = !has_collections || self.collapsed_directories.is_empty();
        let weak_dismiss = cx.entity().downgrade();
        let mut menu = gpui_glint::components::ContextMenu::new(
            "request-tree-context-menu",
            position,
        )
        .width(180.)
        .theme(self.theme(cx))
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
                        .theme(self.theme(cx))
                        .render()
                        .debug_selector(move || selector.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_directory_menu_action(
                                collection,
                                action_path.clone(),
                                action,
                                window,
                                cx,
                            );
                        }));
                    if action == 3 {
                        item = item.text_color(rgb(self.theme(cx).tokens().danger));
                    }
                    menu = menu.child(item);
                }
            }
            Some(model::TreeNode::Request(index)) => {
                menu = menu
                    .child(
                        MenuItem::new(format!("tree-context-copy-request:{index}"), "复制请求")
                            .icon(Icon::Copy)
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector(move || format!("tree-context-copy-request:{index}").into())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_context_menu = None;
                                this.duplicate_request(index, cx);
                            })),
                    )
                    .child(
                        MenuItem::new(format!("tree-context-delete-request:{index}"), "删除请求")
                            .icon(Icon::Trash)
                            .theme(self.theme(cx))
                            .render()
                            .text_color(rgb(self.theme(cx).tokens().danger))
                            .debug_selector(move || format!("tree-context-delete-request:{index}").into())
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
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector(|| "tree-context-create-collection".into())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.tree_context_menu = None;
                                this.edit_collection(window, cx);
                            })),
                    )
                    .child(
                        MenuItem::new("tree-context-import-curl", "从 cURL 导入")
                            .icon(Icon::Download)
                            .theme(self.theme(cx))
                            .render()
                            .debug_selector(|| "tree-context-import-curl".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tree_context_menu = None;
                                this.open_curl_import(cx);
                            })),
                    );
                for entry in {
                    let host = self.plugin_host.read(cx);
                    plugins::collection_importers(host.catalog(), host.disabled())
                } {
                    let item_id = format!("tree-context-import-{}", entry.key);
                    let title = entry.title.clone();
                    let action = entry.clone();
                    menu = menu.child(
                        MenuItem::new(item_id, title)
                            .icon(Icon::Download)
                            .theme(self.theme(cx))
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.tree_context_menu = None;
                                this.import_collection_with_plugin(action.clone(), cx);
                            })),
                    );
                }
            }
        }
        menu = menu
            .child(gpui_glint::components::menu_separator(self.theme(cx)))
            .child(
                MenuItem::new("tree-collapse-all", "折叠全部")
                    .icon(Icon::Collapse)
                    .disabled(all_collapsed)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "tree-collapse-all".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.collapse_all_directories(cx);
                    })),
            )
            .child(
                MenuItem::new("tree-expand-all", "展开全部")
                    .icon(Icon::Expand)
                    .disabled(all_expanded)
                    .theme(self.theme(cx))
                    .render()
                    .debug_selector(|| "tree-expand-all".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.expand_all_directories(cx);
                    })),
            );
        Some(menu.render(cx))
    }

    pub(super) fn group_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let edit = self.group_edit.as_ref()?;
        let p = self.theme(cx).palette();
        let title = match edit {
            GroupEdit::CreateCollection => "创建集合",
            GroupEdit::RenameCollection(_) => "重命名集合",
            GroupEdit::CreateEnvironment => "创建环境",
            GroupEdit::Create(_) => "新建目录",
            _ => "重命名目录",
        };
        let weak_cancel = cx.entity().downgrade();
        let weak_submit = cx.entity().downgrade();
        Some(
            gpui_glint::components::FormDialog::new("group-dialog", title)
                .content_debug_selector("group-name-editor")
                .width(360.)
                .theme(self.theme(cx))
                .cancel_kind(ButtonKind::Gray)
                .button_size(ButtonSize::Mini)
                .submit_label("确定")
                .cancel_debug_selector("group-name-cancel")
                .submit_debug_selector("group-name-save")
                .focus_handles([self.group_name.read(cx).focus_handle(cx)])
                .child(
                    div()
                        .h(px(30.))
                        .px_2()
                        .border_1()
                        .border_color(rgb(p.border))
                        .rounded_md()
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                            match event.keystroke.key.as_str() {
                                "enter" => this.save_group(cx),
                                "escape" => {
                                    this.group_edit = None;
                                    this.group_error = None;
                                    cx.notify();
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                            if this.group_edit.is_none() {
                                window.focus(&this.focus, cx);
                            }
                        }))
                        .child(self.group_name.clone()),
                )
                .error(self.group_error.clone())
                .on_cancel(move |window, cx| {
                    let _ = weak_cancel.update(cx, |this, cx| {
                        this.group_edit = None;
                        this.group_error = None;
                        window.focus(&this.focus, cx);
                        cx.notify();
                    });
                })
                .on_submit(move |window, cx| {
                    let _ = weak_submit.update(cx, |this, cx| {
                        this.save_group(cx);
                        if this.group_edit.is_none() {
                            window.focus(&this.focus, cx);
                        }
                    });
                })
                .render(),
        )
    }

    pub(super) fn open_directory_settings(
        &mut self,
        collection: usize,
        path: String,
        cx: &mut Context<Self>,
    ) {
        self.capture_draft(cx);
        self.cancel_request_name(cx);
        self.tree_menu = None;
        self.tree_delete = None;
        self.current_collection = collection;
        self.current_directory = path.clone();
        if matches!(self.page, crate::Page::Plugins | crate::Page::Environments) {
            self.page = crate::Page::Requests;
        }
        let groups = self.workspace.collections[collection].clone();
        let catalog = self.plugin_host.read(cx).catalog().to_vec();
        let completions = self.environment_completions_for(cx, Some(&groups.collection));
        let oauth_source = self.snapshot(cx).oauth;
        let presets = plugins::oauth_presets(&self.enabled_plugin_catalog(cx));
        let editor = cx.new(|cx| {
            let mut editor = directory_ui::DirectorySettings::new(
                collection,
                path,
                &groups,
                &catalog,
                completions,
                cx,
            );
            editor.oauth_source = oauth_source;
            editor.set_auth_presets(presets, cx);
            editor
        });
        self.directory_subscription = Some(cx.subscribe(
            &editor,
            |this, _, event: &directory_ui::SaveDefaults, cx| {
                if let Some(groups) = this
                    .workspace
                    .collections
                    .get_mut(event.collection)
                    .filter(|g| g.contains(&event.path))
                {
                    groups
                        .defaults
                        .insert(event.path.clone(), event.defaults.clone());
                    this.workspace.storage_dirty = true;
                    this.persist(cx);
                    let toast = match &this.workspace.storage_error {
                        Some(error) => Toast::new("目录默认配置保存失败")
                            .description(error.clone())
                            .kind(ToastKind::Error),
                        None => Toast::new("目录默认配置已保存").kind(ToastKind::Success),
                    };
                    this.toasts.update(cx, |host, cx| host.push(toast, cx));
                }
            },
        ));
        self.directory_settings = Some(editor);
        cx.notify();
    }
}

#[cfg(test)]
mod tree_context_menu_tests {
    use super::*;

    #[gpui::test]
    fn request_tree_context_menu_collapses_and_expands_all_directories(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("tree-context.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            let woa = host.workspace.create_collection("WOA").unwrap();
            host.workspace
                .create_directory(woa, "", "应用消息")
                .unwrap();
            host.workspace
                .create_directory(woa, "应用消息", "回调")
                .unwrap();
            let admin = host.workspace.create_collection("Admin").unwrap();
            host.workspace.create_directory(admin, "", "权限").unwrap();
            host
        });
        window.run_until_parked();

        let tree_bounds = window
            .debug_bounds("request-tree")
            .expect("request-tree should be rendered");
        window.simulate_mouse_down(
            tree_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-collapse-all").is_some());
        assert!(window.debug_bounds("tree-expand-all").is_some());

        // Right-clicking a directory shows directory actions alongside collapse/expand all.
        let dir_bounds = window
            .debug_bounds("dir:0:应用消息")
            .expect("directory row should be rendered");
        window.simulate_mouse_down(
            dir_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        window.run_until_parked();
        assert!(window.debug_bounds("tree-context-dir-action:0:应用消息:0").is_some());
        assert!(window.debug_bounds("tree-context-dir-action:0:应用消息:3").is_some());
        assert!(window.debug_bounds("tree-collapse-all").is_some());

        host.update(window, |host, cx| {
            assert!(host.tree_context_menu.is_some());
            host.collapse_all_directories(cx);
            assert!(host.tree_context_menu.is_none());
            assert!(host.collapsed_directories.contains(&(0, String::new())));
            assert!(host.collapsed_directories.contains(&(0, "应用消息".into())));
            assert!(
                host.collapsed_directories
                    .contains(&(0, "应用消息/回调".into()))
            );
            assert!(host.collapsed_directories.contains(&(1, String::new())));
            assert!(host.collapsed_directories.contains(&(1, "权限".into())));
            assert!(host.all_directories_collapsed());

            host.expand_all_directories(cx);
            assert!(host.collapsed_directories.is_empty());
            assert!(!host.all_directories_collapsed());
        });
    }
}
