//! Host-level environment coordination, completion resolution, and Workbench ↔ EnvironmentView bridge.

use super::*;

impl Workbench {
    pub(super) fn environment_snapshot(&self, cx: &App) -> environment_ui::EnvironmentSnapshot {
        environment_ui::EnvironmentSnapshot {
            workspace_id: self.workspace.storage.workspace_id.clone(),
            selected_environment: self.selected_environment(cx),
            environments: self.workspace.environments.clone(),
            collections: self.workspace.collections.clone(),
            proxies: self.workspace.proxies.clone(),
        }
    }

    pub(super) fn environment_values(
        &self,
        index: usize,
        collection: Option<&str>,
    ) -> environment::EnvironmentValues {
        self.workspace
            .effective_environment_values(index, collection)
    }

    pub(super) fn active_environment_values(&self, cx: &App) -> environment::EnvironmentValues {
        self.environment_values(
            self.selected_environment(cx),
            self.workspace
                .request(self.active)
                .map(|r| r.collection.as_str()),
        )
    }

    pub(super) fn environment_completions(&self, cx: &App) -> Vec<TextCompletion> {
        self.environment_completions_for(
            cx,
            self.workspace
                .request(self.active)
                .map(|r| r.collection.as_str()),
        )
    }

    pub(super) fn environment_completions_for(
        &self,
        cx: &App,
        collection: Option<&str>,
    ) -> Vec<TextCompletion> {
        let index = self.selected_environment(cx);
        let mut entries = std::collections::BTreeMap::new();
        let chain = self.workspace.environment_chain(index);
        for &env_idx in &chain {
            let env_name = self.environment_name(env_idx);
            let scope = if env_idx == index {
                "全局变量".to_owned()
            } else {
                format!("继承自 {env_name} · 全局")
            };
            for variable in &self.workspace.environments[env_idx].variables.variables {
                entries.insert(
                    variable.name.clone(),
                    TextCompletion::new(
                        &variable.name,
                        if variable.secret {
                            format!("{scope} · 敏感")
                        } else {
                            scope.clone()
                        },
                    ),
                );
            }
        }
        if let Some(collection_group) = collection.and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| c.collection == name)
        }) {
            for &env_idx in &chain {
                let env_name = self.environment_name(env_idx);
                if let Some(local) = collection_group.environments.get(env_name) {
                    let scope = if env_idx == index {
                        "集合变量".to_owned()
                    } else {
                        format!("继承自 {env_name} · 集合")
                    };
                    for variable in &local.variables {
                        entries.insert(
                            variable.name.clone(),
                            TextCompletion::new(
                                &variable.name,
                                if variable.secret {
                                    format!("{scope} · 敏感")
                                } else {
                                    scope.clone()
                                },
                            ),
                        );
                    }
                }
            }
        }
        if let Some(collection) = collection.and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| c.collection == name)
        }) {
            for name in collection.file_variables.keys() {
                for (field, description) in [
                    ("name", "文件名"),
                    ("size", "文件字节数"),
                    ("sha256", "文件 SHA-256"),
                ] {
                    let expression = format!("{name}.{field}");
                    entries.insert(
                        expression.clone(),
                        TextCompletion::new(expression, description),
                    );
                }
            }
        }
        let mut completions: Vec<_> = entries.into_values().collect();
        completions.extend(
            template::METHOD_EXAMPLES
                .iter()
                .map(|(expression, description)| {
                    TextCompletion::new(
                        expression.trim_start_matches("{{").trim_end_matches("}}"),
                        format!("内置函数 · {description}"),
                    )
                }),
        );
        completions
    }

    pub(super) fn scoped_environment_mut(
        &mut self,
        index: usize,
        collection: Option<&str>,
    ) -> Result<&mut EnvironmentVariables, String> {
        if let Some(name) = collection {
            let environment = self.environment_name(index).to_owned();
            let collection = self
                .workspace
                .collections
                .iter_mut()
                .find(|c| c.collection == name)
                .ok_or("集合不存在")?;
            Ok(collection.environments.entry(environment).or_default())
        } else {
            Ok(&mut self.workspace.environments[index].variables)
        }
    }

    pub(super) fn environment_name(&self, index: usize) -> &str {
        self.workspace
            .environment(index)
            .map(|e| e.name.as_str())
            .unwrap_or("不使用环境")
    }

    pub(super) fn effective_proxy(&self, index: usize) -> environment::ProxySettings {
        let variables = &self.workspace.environments[index].variables;
        variables
            .proxy_id
            .as_ref()
            .and_then(|id| {
                self.workspace
                    .proxies
                    .iter()
                    .find(|profile| &profile.id == id)
            })
            .map(|profile| profile.settings.clone())
            .unwrap_or_else(|| variables.proxy.clone())
    }

    pub(super) fn validate_proxy_binding_value(
        &self,
        index: usize,
        binding: Option<&str>,
    ) -> Result<(), String> {
        if let Some(id) = binding {
            if index == 0 {
                return Err("不使用环境时不能绑定代理".into());
            }
            if !self.workspace.proxies.iter().any(|p| p.id == id) {
                return Err("绑定的代理不存在".into());
            }
        }
        Ok(())
    }

    pub(super) fn environment_select_options(&self) -> Vec<SelectOption> {
        let mut options = Vec::new();
        if let Some(first) = self.workspace.environments.first() {
            options.push(SelectOption::new("0", first.name.clone()));
        }
        fn build_node(
            environments: &[crate::workspace_service::EnvironmentEntry],
            index: usize,
            visited: &mut HashSet<usize>,
        ) -> SelectOption {
            visited.insert(index);
            let name = environments[index].name.clone();
            let mut children = Vec::new();
            for child in 1..environments.len() {
                if !visited.contains(&child)
                    && environments[child].variables.parent.as_deref() == Some(name.as_str())
                {
                    children.push(build_node(environments, child, visited));
                }
            }
            SelectOption::new(index.to_string(), name).children(children)
        }
        let mut visited = HashSet::new();
        for index in 1..self.workspace.environments.len() {
            let has_valid_parent = self.workspace.environments[index]
                .variables
                .parent
                .as_deref()
                .and_then(|name| self.workspace.environment_index_by_name(name))
                .is_some_and(|parent| parent != 0 && parent != index);
            if !has_valid_parent && !visited.contains(&index) {
                options.push(build_node(&self.workspace.environments, index, &mut visited));
            }
        }
        for index in 1..self.workspace.environments.len() {
            if !visited.contains(&index) {
                options.push(build_node(&self.workspace.environments, index, &mut visited));
            }
        }
        options
    }

    pub(super) fn reference_resolver(&self, cx: &App) -> TextReferenceResolver {
        self.request_reference_resolver(
            &self.snapshot(cx),
            self.workspace
                .request(self.active)
                .map(|request| request.collection.as_str()),
            cx,
        )
    }

    pub(super) fn request_reference_resolver(
        &self,
        draft: &Draft,
        collection: Option<&str>,
        cx: &App,
    ) -> TextReferenceResolver {
        let values = self.environment_values(self.selected_environment(cx), collection);
        let resolver = template::TemplateResolver::for_preview(&values, draft);
        std::rc::Rc::new(move |expression| resolver.resolve(expression))
    }

    pub(super) fn sync_reference_inputs(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_environment(cx);
        self.variables
            .update(cx, |view, cx| view.set_selected_environment(selected, cx));
        let resolver = self.reference_resolver(cx);
        let mut completions = self.environment_completions(cx);
        let oauth_completions = completions.clone();
        let draft = self.snapshot(cx);
        for cookie in draft
            .cookies
            .iter()
            .filter(|pair| pair.enabled && !pair.key.trim().is_empty())
        {
            completions.push(TextCompletion::new(
                format!(
                    "cookie('{}')",
                    cookie.key.replace('\\', "\\\\").replace('\'', "\\'")
                ),
                "读取请求 Cookie",
            ));
        }
        for row in self
            .params
            .iter()
            .chain(self.headers.iter())
            .chain(self.cookies.iter())
            .chain(self.form.iter())
        {
            for entry in [&row.key, &row.value] {
                entry.update(cx, |entry, cx| {
                    entry.set_reference_resolver(Some(resolver.clone()), cx);
                    entry.set_completions(completions.clone(), cx)
                });
            }
        }
        let oauth_resolver = template::TemplateResolver::new(&self.active_environment_values(cx));
        let oauth_resolver: TextReferenceResolver =
            std::rc::Rc::new(move |expression| oauth_resolver.resolve(expression));
        for entry in self
            .oauth
            .fields
            .iter()
            .chain(std::iter::once(&self.oauth.secret))
            .chain(self.oauth.inherited_fields.iter())
        {
            entry.update(cx, |entry, cx| {
                entry.set_reference_resolver(Some(oauth_resolver.clone()), cx);
                entry.set_completions(oauth_completions.clone(), cx)
            });
        }
        for field in [&self.endpoint, &self.authentication] {
            field.update(cx, |field, cx| {
                field.set_reference_resolver(Some(resolver.clone()), cx);
                field.set_completions(completions.clone(), cx)
            });
        }
        self.body.update(cx, |body, cx| {
            body.set_reference_resolver(Some(resolver.clone()), cx);
            body.set_completions(completions.clone(), cx);
        });
        self.sync_extractor_cells(cx);
        if let Some(editor) = &self.directory_settings {
            let collection = self
                .workspace
                .collections
                .get(editor.read(cx).collection)
                .map(|c| c.collection.as_str());
            let completions = self.environment_completions_for(cx, collection);
            editor.update(cx, |editor, cx| {
                editor.set_context(completions, cx)
            });
        }
    }

    pub(super) fn selected_environment(&self, cx: &App) -> usize {
        self.environment
            .read(cx)
            .value()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0)
    }

    pub(super) fn sync_proxy_binding_options(&mut self, cx: &mut Context<Self>) {
        let proxies = self.workspace.proxies.clone();
        self.variables
            .update(cx, |view, cx| view.sync_proxy_binding_options(proxies, cx));
    }

    pub(super) fn sync_parent_binding_options(&mut self, cx: &mut Context<Self>) {
        let environments = self.workspace.environments.clone();
        self.variables.update(cx, |view, cx| {
            view.sync_parent_binding_options(environments, false, cx)
        });
    }

    pub(super) fn reset_variable_rows(&mut self, cx: &mut Context<Self>) {
        let snapshot = self.environment_snapshot(cx);
        self.variables
            .update(cx, |view, cx| view.reset_all(snapshot, false, false, cx));
    }

    pub(super) fn reset_environment_rows(&mut self, index: usize, cx: &mut Context<Self>) {
        let snapshot = self.environment_snapshot(cx);
        self.variables
            .update(cx, |view, cx| view.reset_environment(index, snapshot, cx));
    }

    pub(super) fn merge_extracted_variables(
        &mut self,
        index: usize,
        collection: &str,
        names: &[String],
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.environment_snapshot(cx);
        self.variables.update(cx, |view, cx| {
            view.merge_extracted(index, collection, names, snapshot, cx)
        });
    }

    pub(super) fn set_variable_scope(
        &mut self,
        collection: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let snapshot = self.environment_snapshot(cx);
        self.variables.update(cx, |view, cx| {
            view.sync_snapshot(snapshot, cx);
            view.set_scope(collection, cx)
        })
    }

    #[cfg(test)]
    pub(super) fn environment_dirty(&self, cx: &App) -> bool {
        self.variables.read(cx).is_current_dirty(cx)
    }

    pub(super) fn has_unsaved_environment(&self, cx: &App) -> bool {
        self.variables.read(cx).has_unsaved(cx)
    }

    #[cfg(test)]
    pub(super) fn add_variable(&mut self, cx: &mut Context<Self>) {
        self.variables.update(cx, |view, cx| view.add_variable(cx));
    }

    pub(super) fn mcp_environment_editor(&self, index: usize, cx: &App) -> serde_json::Value {
        self.variables.read(cx).mcp_editor_json(index, cx)
    }

    pub(super) fn save_workspace_environment_drafts(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (scope, all_drafts) = self.variables.read(cx).all_save_drafts(cx);
        let mut drafts = Vec::new();
        for draft in all_drafts {
            let index = draft.index;
            let mut environment = if let Some(name) = &scope {
                self.workspace
                    .collections
                    .iter()
                    .find(|c| &c.collection == name)
                    .and_then(|c| c.environments.get(self.environment_name(index)))
                    .cloned()
                    .unwrap_or_default()
            } else {
                self.workspace.environments[index].variables.clone()
            };
            let result = environment.replace(&draft.rows).and_then(|_| {
                if scope.is_none() {
                    self.validate_proxy_binding_value(index, draft.proxy_id.as_deref())?;
                    environment.proxy_id = draft.proxy_id;
                    environment.parent = draft.parent;
                }
                Ok(())
            });
            result.map_err(|error| {
                format!("请先修正环境“{}”：{error}", self.environment_name(index))
            })?;
            drafts.push(environment);
        }
        if scope.is_none() {
            let mut preview = self.workspace.to_stored(self.selected_environment(cx));
            for (index, environment) in drafts.iter().enumerate() {
                preview.variables[index].parent = environment.parent.clone();
            }
            preview.validate()?;
        }
        for (index, environment) in drafts.into_iter().enumerate() {
            *self.scoped_environment_mut(index, scope.as_deref())? = environment;
        }
        self.workspace.storage_dirty = true;
        self.reset_variable_rows(cx);
        self.sync_proxy_bound_environments(cx);
        let selected = self.selected_environment(cx);
        self.mcp_environment_options(selected, cx);
        Ok(())
    }

    pub(super) fn save_environment_variables(&mut self, cx: &mut Context<Self>) {
        let draft = self.variables.read(cx).current_save_draft(cx);
        let index = draft.index;
        let scope = draft.scope;
        match self
            .validate_proxy_binding_value(index, draft.proxy_id.as_deref())
            .and_then(|_| {
                if scope.is_none() && index != 0 {
                    self.workspace
                        .set_environment_parent(index, draft.parent.as_deref())?;
                }
                self.scoped_environment_mut(index, scope.as_deref())?
                    .replace(&draft.rows)
            }) {
            Ok(()) => {
                if scope.is_none() {
                    self.workspace.environments[index].variables.proxy_id = draft.proxy_id;
                }
                self.workspace.storage_dirty = true;
                self.sync_parent_binding_options(cx);
                self.sync_proxy_bound_environments(cx);
                self.reset_environment_rows(index, cx);
                let selected = self.selected_environment(cx);
                self.mcp_environment_options(selected, cx);
                self.ws_invalidate_titles();
                self.ws_select_sync(cx);
                self.notice = format!(
                    "已保存{}的环境设置",
                    self.environment_name(index).to_owned()
                );
                self.persist(cx);
            }
            Err(error) => {
                self.variables
                    .update(cx, |view, cx| view.set_error(Some(error), cx));
            }
        }
        cx.notify();
    }

    pub(super) fn update_collection_file_from_view(
        &mut self,
        workspace_id: &str,
        collection_id: &str,
        name: &str,
        previous_file: Option<&model::FileVariable>,
        next_file: Option<model::FileVariable>,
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
            self.variables.update(cx, |view, cx| {
                view.set_error(Some(format!("文件变量 {name} 已发生变化，请重试")), cx)
            });
            return;
        }
        if let Some(file) = next_file {
            collection.file_variables.insert(name.into(), file);
        } else {
            collection.file_variables.remove(name);
        }
        if previous_file.is_none() {
            self.variables
                .update(cx, |view, cx| view.clear_pending_file(cx));
        }
        self.workspace.storage_dirty = true;
        let snapshot = self.environment_snapshot(cx);
        self.variables.update(cx, |view, cx| {
            view.set_error(None, cx);
            view.sync_snapshot(snapshot, cx);
        });
        self.sync_reference_inputs(cx);
        self.sync_request_preview(cx);
        self.persist(cx);
        cx.notify();
    }
}
