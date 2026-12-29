use super::*;

impl Workbench {
    pub(crate) fn collection_tree_host_context(&self, cx: &App) -> CollectionTreeHostContext {
        let (collapsed, query) = {
            let tree = self.collection_tree.read(cx);
            (
                tree.collapsed_directories.clone(),
                tree.filter.read(cx).value().to_owned(),
            )
        };
        let list = model::tree_list(
            &self.workspace.collections,
            &self.workspace.entries,
            &collapsed,
            &query,
        );
        let rows = list
            .visible_rows()
            .iter()
            .map(|row| match model::tree_entry(row) {
                model::TreeEntry::Directory {
                    collection,
                    path,
                    depth,
                    expanded,
                } => {
                    let label = if path.is_empty() {
                        self.workspace.collections[collection].collection.clone()
                    } else {
                        path.rsplit('/').next().unwrap_or(&path).into()
                    };
                    CollectionTreeRow {
                        node: model::TreeNode::Directory { collection, path },
                        depth,
                        label,
                        expanded: Some(expanded),
                        method: None,
                    }
                }
                model::TreeEntry::Request { index, depth } => {
                    let request = &self.workspace.entries[index].request;
                    CollectionTreeRow {
                        node: model::TreeNode::Request(index),
                        depth,
                        label: request.name.clone(),
                        expanded: None,
                        method: Some(request.draft.method.clone()),
                    }
                }
            })
            .collect();
        let collection_directories = self
            .workspace
            .collections
            .iter()
            .enumerate()
            .map(|(idx, group)| (idx, group.names.clone()))
            .collect();
        let request_names = self
            .workspace
            .requests_iter()
            .map(|r| r.name.clone())
            .collect();
        let importers = {
            let host = self.plugin_host.read(cx);
            plugins::collection_importers(host.catalog(), host.disabled())
        };
        CollectionTreeHostContext {
            has_collections: !self.workspace.collections.is_empty(),
            rows,
            collection_directories,
            request_names,
            active_request: self.active,
            current_collection: self.current_collection,
            current_directory: self.current_directory.clone(),
            importers,
        }
    }

    pub(crate) fn handle_collection_tree_event(
        &mut self,
        event: &CollectionTreeEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            CollectionTreeEvent::AddRequest => self.add_request(cx),
            CollectionTreeEvent::CreateCollection => self.edit_collection_inner(None, cx),
            CollectionTreeEvent::OpenCurlImport => self.open_curl_import(cx),
            CollectionTreeEvent::ImportCollectionWithPlugin(entry) => {
                self.import_collection_with_plugin(entry.clone(), cx);
            }
            CollectionTreeEvent::SelectRequest(index) => self.choose(*index, cx),
            CollectionTreeEvent::SelectDirectory { collection, path } => {
                self.current_collection = *collection;
                self.current_directory = path.clone();
                self.group_edit = None;
                self.group_error = None;
                cx.notify();
            }
            CollectionTreeEvent::OpenDirectorySettings { collection, path } => {
                self.open_directory_settings(*collection, path.clone(), cx);
            }
            CollectionTreeEvent::DirectoryMenuAction {
                collection,
                path,
                action,
            } => {
                self.run_directory_menu_action(*collection, path.clone(), *action, None, cx);
            }
            CollectionTreeEvent::DuplicateRequest(index) => self.duplicate_request(*index, cx),
            CollectionTreeEvent::DeleteRequest(index) => self.delete_request(*index, cx),
            CollectionTreeEvent::DeleteDirectory { collection, path } => {
                self.delete_directory_node(*collection, path, cx);
            }
            CollectionTreeEvent::DropNode {
                source,
                target,
                placement,
            } => {
                self.drop_tree_node(source, target, *placement, cx);
            }
            CollectionTreeEvent::ClearTabMenu => {
                self.tab_menu = None;
                cx.notify();
            }
            CollectionTreeEvent::FocusRoot => {
                self.pending_focus_root = true;
                cx.notify();
            }
        }
    }

    pub(crate) fn sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        if self.page == crate::Page::Proxies {
            return div().size_full().child(self.proxy_sidebar.clone());
        }
        if self.page == crate::Page::Mcp {
            return div().size_full().child(self.mcp_history_sidebar.clone());
        }
        if self.page == crate::Page::Environments {
            return div().size_full().child(self.environment_sidebar.clone());
        }
        let host_context = self.collection_tree_host_context(cx);
        self.collection_tree
            .update(cx, |tree, _| tree.sync_host_context(host_context));
        div().size_full().child(self.collection_tree.clone())
    }

    pub(crate) fn tree_context_menu_view(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let host_context = self.collection_tree_host_context(cx);
        self.collection_tree
            .update(cx, |tree, cx| {
                tree.sync_host_context(host_context);
                tree.render_context_menu(cx)
            })
    }

    pub(crate) fn import_collection_with_plugin(
        &mut self,
        entry: plugins::CollectionImportEntry,
        cx: &mut Context<Self>,
    ) {
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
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

    pub(crate) fn edit_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit_collection_inner(Some(window), cx);
    }

    fn edit_collection_inner(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if matches!(
            self.page,
            crate::Page::Proxies
                | crate::Page::Mcp
                | crate::Page::Plugins
                | crate::Page::Environments
        ) {
            self.page = crate::Page::Requests;
        }
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
        self.group_name
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.group_edit = Some(GroupEdit::CreateCollection);
        self.group_error = None;
        if let Some(window) = window {
            window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn edit_collection_name(
        &mut self,
        collection: usize,
        window: Option<&mut Window>,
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
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
        self.group_name
            .update(cx, |entry, cx| entry.set_value(old.clone(), cx));
        self.group_edit = Some(GroupEdit::RenameCollection(old));
        self.group_error = None;
        if let Some(window) = window {
            window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn sync_groups(&mut self, cx: &mut Context<Self>) {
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

    pub(crate) fn edit_directory(
        &mut self,
        collection: usize,
        parent: String,
        name: Option<String>,
        window: Option<&mut Window>,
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
        if let Some(window) = window {
            window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(crate) fn save_group(&mut self, cx: &mut Context<Self>) {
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
            Some(GroupEdit::Create(parent)) => {
                let parent = parent.clone();
                self.workspace
                    .create_directory(self.current_collection, &parent, &name)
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
                        let collection = self.current_collection;
                        self.collection_tree.update(cx, |tree, cx| {
                            tree.expand_ancestors(collection, &path, cx);
                            tree.expand_ancestors(collection, &parent, cx);
                        });
                    })
            }
            Some(GroupEdit::Rename(old)) => {
                let old = old.clone();
                let parent = RequestGroups::parent(&old);
                let new = if parent.is_empty() {
                    name.trim().to_owned()
                } else {
                    format!("{parent}/{}", name.trim())
                };
                self.workspace
                    .rename_directory(self.current_collection, &old, &name)
                    .map(|_| {
                        let collection = self.current_collection;
                        self.collection_tree.update(cx, |tree, _| {
                            tree.remap_collapsed_after_rename(collection, &old, &new);
                        });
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
                self.collection_tree
                    .update(cx, |tree, cx| tree.clear_filter(cx));
            }
            Err(error) => self.group_error = Some(error),
        }
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn collapse_all_directories(&mut self, cx: &mut Context<Self>) {
        let collections = &self.workspace.collections;
        self.collection_tree
            .update(cx, |tree, cx| tree.collapse_all(collections, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn expand_all_directories(&mut self, cx: &mut Context<Self>) {
        self.collection_tree
            .update(cx, |tree, cx| tree.expand_all(cx));
        cx.notify();
    }

    pub(crate) fn drop_tree_node(
        &mut self,
        source: &model::TreeNode,
        target: &model::TreeNode,
        placement: model::Placement,
        cx: &mut Context<Self>,
    ) {
        use model::{Placement, TreeNode};
        self.directory_settings = None;
        self.capture_draft(cx);
        let old_names = self
            .workspace
            .collections
            .iter()
            .map(|c| c.collection.clone())
            .collect::<Vec<_>>();
        let selected_name = old_names.get(self.current_collection).cloned();
        let moved = if let (
            TreeNode::Directory {
                collection: from,
                path,
            },
            TreeNode::Directory {
                collection: to,
                path: target_path,
            },
        ) = (source, target)
        {
            if path.is_empty() && target_path.is_empty() && placement != Placement::Inside {
                let name = old_names[*from].clone();
                let destination = old_names[*to].clone();
                if from != to {
                    let collection = self.workspace.collections.remove(*from);
                    let position = self
                        .workspace
                        .collections
                        .iter()
                        .position(|c| c.collection == destination)
                        .unwrap()
                        + usize::from(placement == Placement::After);
                    self.workspace.collections.insert(position, collection);
                }
                Ok(TreeNode::Directory {
                    collection: self
                        .workspace
                        .collections
                        .iter()
                        .position(|c| c.collection == name)
                        .unwrap(),
                    path: String::new(),
                })
            } else {
                model::move_node(
                    &mut self.workspace.collections,
                    &mut self.workspace.entries,
                    source,
                    target,
                    placement,
                )
            }
        } else {
            model::move_node(
                &mut self.workspace.collections,
                &mut self.workspace.entries,
                source,
                target,
                placement,
            )
        };
        match moved {
            Ok(moved) => {
                let remap = |collection: usize, path: String| {
                    if let (
                        TreeNode::Directory {
                            collection: from,
                            path: old,
                        },
                        TreeNode::Directory {
                            collection: to,
                            path: next,
                        },
                    ) = (source, &moved)
                    {
                        if !old.is_empty()
                            && collection == *from
                            && (path == *old || path.starts_with(&format!("{old}/")))
                        {
                            return (*to, format!("{next}{}", &path[old.len()..]));
                        }
                    }
                    (
                        self.workspace
                            .collections
                            .iter()
                            .position(|c| Some(&c.collection) == old_names.get(collection))
                            .unwrap_or(0),
                        path,
                    )
                };
                let (c, path) = remap(self.current_collection, self.current_directory.clone());
                self.current_collection = c;
                self.current_directory = path;
                if let Some(name) = selected_name {
                    if matches!(source, TreeNode::Directory { path, .. } if path.is_empty()) {
                        self.current_collection = self
                            .workspace
                            .collections
                            .iter()
                            .position(|c| c.collection == name)
                            .unwrap_or(0);
                    }
                }
                let (collection, parent) = match &moved {
                    TreeNode::Directory { collection, path } => {
                        (*collection, RequestGroups::parent(path).to_owned())
                    }
                    TreeNode::Request(index) => {
                        let req = &self.workspace.entries[*index].request;
                        (
                            self.workspace
                                .collections
                                .iter()
                                .position(|c| c.collection == req.collection)
                                .unwrap(),
                            req.group.clone(),
                        )
                    }
                };
                self.collection_tree.update(cx, |tree, cx| {
                    tree.collapsed_directories = std::mem::take(&mut tree.collapsed_directories)
                        .into_iter()
                        .map(|(c, p)| remap(c, p))
                        .collect();
                    tree.expand_ancestors(collection, &parent, cx);
                    tree.hovered_tree_row = None;
                    tree.tree_menu = None;
                    tree.tree_drop = None;
                });
                self.workspace.storage_dirty = true;
                self.group_edit = None;
                self.notice = "已移动节点".into();
                self.sync_commands(cx);
                self.persist(cx);
            }
            Err(error) => {
                self.collection_tree
                    .update(cx, |tree, _| tree.tree_drop = None);
                self.notice = error;
            }
        }
        cx.notify();
    }

    pub(crate) fn run_directory_menu_action(
        &mut self,
        collection: usize,
        path: String,
        action: usize,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
        if action == 2 && path.is_empty() {
            self.edit_collection_name(collection, window, cx);
            return;
        }
        self.current_collection = collection;
        self.current_directory = path.clone();
        match action {
            0 => self.add_request_to(path, cx),
            1 => self.edit_directory(collection, path, None, window, cx),
            2 => self.edit_directory(collection, path.clone(), Some(path), window, cx),
            5 => {
                let name = self.workspace.collections[collection].collection.clone();
                match self.set_variable_scope(Some(name), cx) {
                    Ok(()) => {
                        let selected = self.selected_environment(cx);
                        self.variables.update(cx, |view, cx| {
                            view.select_editing_environment(selected, false, cx);
                        });
                    }
                    Err(error) => {
                        self.variables
                            .update(cx, |view, cx| view.set_error(Some(error), cx));
                    }
                }
                self.page = crate::Page::Environments;
                cx.notify();
            }
            4 => {
                if let Some(window) = window {
                    window.focus(&self.focus, cx);
                } else {
                    self.pending_focus_root = true;
                }
                self.open_directory_settings(collection, path, cx);
            }
            _ => {
                self.collection_tree.update(cx, |tree, cx| {
                    tree.tree_delete = Some(model::TreeNode::Directory { collection, path });
                    cx.notify();
                });
            }
        }
    }

    pub(crate) fn duplicate_request(&mut self, index: usize, cx: &mut Context<Self>) {
        self.flush_request_editors(cx);
        self.capture_draft(cx);
        let Some(source) = self.workspace.request(index).cloned() else {
            return;
        };
        let base = format!("{} 副本", source.name);
        let mut name = base.clone();
        let mut suffix = 2;
        while self
            .workspace
            .requests_iter()
            .any(|r| r.collection == source.collection && r.group == source.group && r.name == name)
        {
            name = format!("{base} {suffix}");
            suffix += 1;
        }
        let i = self.workspace.push_request(Request {
            id: model::new_id(),
            tree_order: 0,
            name: name.clone(),
            collection: source.collection,
            group: source.group,
            draft: source.draft.clone(),
            versions: vec![Record {
                id: model::new_id(),
                tag: String::new(),
                source: Default::default(),
                environment_name: None,
                draft: source.draft,
                label: "v1".into(),
                time: record_time(),
                detail: "复制请求".into(),
                elapsed_ms: None,
                exchange: None,
            }],
            history: vec![],
        });
        let _ = model::move_node(
            &mut self.workspace.collections,
            &mut self.workspace.entries,
            &model::TreeNode::Request(i),
            &model::TreeNode::Request(index),
            model::Placement::After,
        );
        self.current_versions.push(0);
        self.workspace.storage_dirty = true;
        self.choose(i, cx);
        self.notice = format!("已复制请求 {name}");
        self.sync_groups(cx);
        cx.notify();
    }

    pub(crate) fn delete_directory_node(
        &mut self,
        collection: usize,
        path: &str,
        cx: &mut Context<Self>,
    ) {
        self.directory_settings = None;
        if let Some(group) = self.workspace.collections.get_mut(collection) {
            group.remove(path, &mut self.workspace.entries);
            self.collection_tree.update(cx, |tree, _| {
                tree.retain_collapsed_after_delete(collection, path);
            });
            self.current_collection = collection;
            self.current_directory = RequestGroups::parent(path).to_owned();
            self.group_edit = None;
            self.workspace.storage_dirty = true;
            self.notice = "已删除目录，请求保留在上级目录中".into();
            self.sync_groups(cx);
        }
        cx.notify();
    }

    pub(crate) fn group_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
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

    pub(crate) fn open_directory_settings(
        &mut self,
        collection: usize,
        path: String,
        cx: &mut Context<Self>,
    ) {
        self.capture_draft(cx);
        self.cancel_request_name(cx);
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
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
