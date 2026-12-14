use super::*;
use std::rc::Rc;

pub(super) struct State {
    pub(super) editing_environment: usize,
    pub(super) editing_collection: Option<String>,
    pub(super) revealed: HashSet<(usize, u64)>,
    pub(super) delete: Option<(usize, u64)>,
    pub(super) search: Entity<TextEntry>,
    pub(super) file_name: Entity<TextEntry>,
    pub(super) pending_file: Option<String>,
    pub(super) file_table: Entity<DataTable>,
    pub(super) error: Option<String>,
    pub(super) rows: Vec<Vec<VariableInput>>,
    pub(super) parent_inputs: Vec<ParentBindingInput>,
    pub(super) table: Entity<DataTable>,
    pub(super) next_row: u64,
}

impl State {
    pub(super) fn new(
        environment_count: usize,
        cx: &mut Context<Workbench>,
    ) -> (Self, Vec<Subscription>) {
        let search = Workbench::entry("", "搜索变量名称…", cx);
        let file_name = Workbench::entry("", "文件变量名（默认 upload）", cx);
        let table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("变量名称", 180.).flexible(),
                    TableColumn::new("变量值", 240.).flexible(),
                    // Compact cells reserve 8px on each side, plus a gap to row actions.
                    TableColumn::new("类型", 106.),
                    TableColumn::new("过期时间", 170.),
                    TableColumn::new("", 76.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无环境变量。")
            .add_row("添加一行")
        });
        let file_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("变量名称", 135.).flexible(),
                    TableColumn::new("文件路径", 240.).flexible(),
                    TableColumn::new("字节数", 90.),
                    TableColumn::new("SHA-256", 200.).flexible(),
                    TableColumn::new("", 68.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无文件变量。")
            .add_row("添加一行")
        });
        let subscriptions = vec![
            cx.observe(&search, |this: &mut Workbench, _, cx| {
                this.sync_variable_table(cx);
                cx.notify();
            }),
            cx.subscribe(&table, |this: &mut Workbench, _, event: &TableEvent, cx| {
                if let TableEvent::AddRow = event {
                    this.add_variable(cx);
                }
            }),
            cx.subscribe(
                &file_table,
                |this: &mut Workbench, _, event: &TableEvent, cx| {
                    if let TableEvent::AddRow = event {
                        this.add_file_variable(cx);
                    }
                },
            ),
        ];
        (
            Self {
                editing_environment: 0,
                editing_collection: None,
                revealed: HashSet::new(),
                delete: None,
                search,
                file_name,
                pending_file: None,
                file_table,
                error: None,
                rows: vec![vec![]; environment_count],
                parent_inputs: Vec::new(),
                table,
                next_row: 0,
            },
            subscriptions,
        )
    }
}

pub(super) struct ParentBindingInput {
    pub(super) parent: Option<String>,
    pub(super) select: Entity<Select>,
    _subscription: Subscription,
}

pub(super) struct ProxyBindingInput {
    pub(super) binding: Option<String>,
    pub(super) select: Entity<Select>,
    _subscription: Subscription,
}
#[derive(Clone)]
pub(super) struct VariableInput {
    id: u64,
    pub(super) name: Entity<TextEntry>,
    pub(super) value: Entity<TextEntry>,
    pub(super) kind: Entity<Select>,
    _subscriptions: Rc<Vec<Subscription>>,
}
impl Workbench {
    pub(super) fn environment_values(
        &self,
        index: usize,
        collection: Option<&str>,
    ) -> environment::EnvironmentValues {
        self.workspace.effective_environment_values(index, collection)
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
    pub(super) fn editor_environment(&self, index: usize) -> EnvironmentVariables {
        if let Some(name) = &self.variables.editing_collection {
            self.workspace
                .collections
                .iter()
                .find(|c| &c.collection == name)
                .and_then(|c| c.environments.get(self.environment_name(index)))
                .cloned()
                .unwrap_or_default()
        } else {
            self.workspace.environments[index].variables.clone()
        }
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
    pub(super) fn set_variable_scope(
        &mut self,
        collection: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.variables.editing_collection == collection {
            return Ok(());
        }
        if self.has_unsaved_environment(cx) {
            return Err("请先保存或放弃当前作用域的修改".into());
        }
        if collection.as_ref().is_some_and(|name| {
            !self
                .workspace
                .collections
                .iter()
                .any(|c| &c.collection == name)
        }) {
            return Err("集合不存在".into());
        }
        self.variables.editing_collection = collection;
        self.reset_variable_rows(cx);
        Ok(())
    }
    pub(super) fn mcp_environment_editor(&self, index: usize, cx: &App) -> serde_json::Value {
        let rows = self.variables.rows[index]
            .iter()
            .map(|row| {
                serde_json::json!({
                    "name":row.name.read(cx).value(),"value":row.value.read(cx).value(),
                    "secret":row.kind.read(cx).value().is_some_and(|kind| kind.as_ref() == "secret")
                })
            })
            .collect::<Vec<_>>();
        let binding = &self.proxy.inputs[index].binding;
        let proxy = binding
            .as_ref()
            .and_then(|id| self.workspace.proxies.iter().find(|p| &p.id == id))
            .map(|p| p.settings.clone())
            .unwrap_or_default();
        serde_json::json!({"variables":rows,"proxy_id":binding,"proxy":proxy})
    }

    fn variable_input(
        &mut self,
        name: &str,
        value: &str,
        secret: bool,
        cx: &mut Context<Self>,
    ) -> VariableInput {
        let id = self.variables.next_row;
        self.variables.next_row += 1;
        let name = Self::entry(name, "变量名称", cx);
        let value = Self::entry(value, "变量值", cx);
        let theme = self.theme;
        for entry in [&name, &value] {
            entry.update(cx, |entry, cx| entry.set_theme(theme, cx));
        }
        let kind = cx.new(|cx| {
            Select::new(
                [
                    SelectOption::new("text", "文本"),
                    SelectOption::new("secret", "敏感"),
                ],
                cx,
            )
            .selected(if secret { "secret" } else { "text" })
            .searchable(false)
            .width(78.)
            .min_width(60.)
            .theme(theme)
        });
        let mut subscriptions = vec![];
        for entry in [&name, &value] {
            subscriptions.push(cx.observe(entry, |this: &mut Self, _, cx| {
                this.variables.error = None;
                cx.notify();
            }));
        }
        subscriptions.push(cx.subscribe(
            &kind,
            |this: &mut Self, select, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                select.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                this.variables.revealed.clear();
                this.sync_variable_table(cx);
                cx.notify();
            },
        ));
        VariableInput {
            id,
            name,
            value,
            kind,
            _subscriptions: Rc::new(subscriptions),
        }
    }
    pub(super) fn reset_variable_rows(&mut self, cx: &mut Context<Self>) {
        while self.proxy.inputs.len() < self.workspace.environments.len() {
            self.add_proxy_input(cx);
        }
        self.sync_parent_binding_options(cx);
        for index in 0..self.workspace.environments.len() {
            self.reset_environment_rows(index, cx);
        }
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
    pub(super) fn parent_binding_options(&self, index: usize) -> Vec<SelectOption> {
        let mut options = vec![SelectOption::new("", "无（顶级环境）")];
        for (candidate, depth) in self.workspace.environment_tree_order() {
            if candidate == index || self.workspace.is_environment_ancestor(index, candidate) {
                continue;
            }
            let name = &self.workspace.environments[candidate].name;
            let label = if depth == 0 {
                name.clone()
            } else {
                format!("{}↳ {name}", "  ".repeat(depth.saturating_sub(1)))
            };
            options.push(SelectOption::new(name.clone(), label));
        }
        options
    }
    pub(super) fn add_parent_input(&mut self, cx: &mut Context<Self>) {
        let index = self.variables.parent_inputs.len();
        let parent = self
            .workspace
            .environments
            .get(index)
            .and_then(|env| env.variables.parent.clone());
        let options = self.parent_binding_options(index);
        let theme = self.theme;
        let select = cx.new(|cx| {
            Select::new(options, cx)
                .selected(parent.clone().unwrap_or_default())
                .width(180.)
                .theme(theme)
        });
        let subscription = cx.subscribe(&select, |this, select, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            let Some(env_index) = this
                .variables
                .parent_inputs
                .iter()
                .position(|input| input.select == select)
            else {
                return;
            };
            let next = (!value.is_empty()).then(|| value.to_string());
            if let Some(ref parent_name) = next {
                let Some(parent_idx) = this.workspace.environment_index_by_name(parent_name) else {
                    return;
                };
                if parent_idx == 0
                    || parent_idx == env_index
                    || this.workspace.is_environment_ancestor(env_index, parent_idx)
                {
                    return;
                }
            }
            this.variables.parent_inputs[env_index].parent = next;
            select.update(cx, |select, cx| {
                select.set_selected(Some(value.clone()), cx)
            });
            this.variables.error = None;
            cx.notify();
        });
        self.variables.parent_inputs.push(ParentBindingInput {
            parent,
            select,
            _subscription: subscription,
        });
    }
    pub(super) fn sync_parent_binding_options(&mut self, cx: &mut Context<Self>) {
        while self.variables.parent_inputs.len() < self.workspace.environments.len() {
            self.add_parent_input(cx);
        }
        self.variables
            .parent_inputs
            .truncate(self.workspace.environments.len());
        for index in 0..self.variables.parent_inputs.len() {
            let options = self.parent_binding_options(index);
            let selected = self.variables.parent_inputs[index]
                .parent
                .clone()
                .unwrap_or_default();
            self.variables.parent_inputs[index]
                .select
                .update(cx, |select, cx| {
                    select.set_options(options, cx);
                    select.set_selected(Some(selected.into()), cx);
                    select.close(cx);
                });
        }
    }
    pub(super) fn add_proxy_input(&mut self, cx: &mut Context<Self>) {
        let binding = self.workspace.environments[self.proxy.inputs.len()]
            .variables
            .proxy_id
            .clone();
        let options = self.proxy_binding_options();
        let theme = self.theme;
        let select = cx.new(|cx| {
            Select::new(options, cx)
                .selected(binding.clone().unwrap_or_default())
                .width(180.)
                .theme(theme)
        });
        let subscription = cx.subscribe(&select, |this, select, event: &SelectEvent, cx| {
            let SelectEvent::Changed(value) = event;
            if !value.is_empty()
                && !this
                    .workspace
                    .proxies
                    .iter()
                    .any(|p| p.id == value.as_ref())
            {
                return;
            }
            if let Some(input) = this
                .proxy
                .inputs
                .iter_mut()
                .find(|input| input.select == select)
            {
                input.binding = (!value.is_empty()).then(|| value.to_string());
                select.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                this.variables.error = None;
                cx.notify();
            }
        });
        self.proxy.inputs.push(ProxyBindingInput {
            binding,
            select,
            _subscription: subscription,
        });
        while self.variables.parent_inputs.len() < self.proxy.inputs.len()
            && self.variables.parent_inputs.len() < self.workspace.environments.len()
        {
            self.add_parent_input(cx);
        }
    }
    pub(super) fn merge_extracted_variables(
        &mut self,
        index: usize,
        collection: &str,
        names: &[String],
        cx: &mut Context<Self>,
    ) {
        if self.variables.editing_collection.as_deref() != Some(collection) {
            return;
        }
        let variables = self.editor_environment(index).variables;
        for variable in variables.iter().filter(|v| names.contains(&v.name)) {
            if let Some(row) = self.variables.rows[index]
                .iter()
                .find(|row| row.name.read(cx).value() == variable.name)
            {
                row.value
                    .update(cx, |entry, cx| entry.set_value(variable.value.clone(), cx));
            } else {
                let row = self.variable_input(&variable.name, &variable.value, variable.secret, cx);
                self.variables.rows[index].push(row);
            }
        }
        self.sync_variable_table(cx);
    }
    pub(super) fn reset_environment_rows(&mut self, index: usize, cx: &mut Context<Self>) {
        self.proxy.inputs[index].binding = self.workspace.environments[index]
            .variables
            .proxy_id
            .clone();
        let binding = self.proxy.inputs[index].binding.clone().unwrap_or_default();
        self.proxy.inputs[index].select.update(cx, |select, cx| {
            select.set_selected(Some(binding.into()), cx);
            select.close(cx);
        });
        while self.variables.parent_inputs.len() < self.workspace.environments.len() {
            self.add_parent_input(cx);
        }
        if let Some(parent_input) = self.variables.parent_inputs.get_mut(index) {
            parent_input.parent = self.workspace.environments[index].variables.parent.clone();
            let selected = parent_input.parent.clone().unwrap_or_default();
            parent_input.select.update(cx, |select, cx| {
                select.set_selected(Some(selected.into()), cx);
                select.close(cx);
            });
        }
        let variables = self.editor_environment(index).variables;
        self.variables.rows[index] = variables
            .iter()
            .map(|v| self.variable_input(&v.name, &v.value, v.secret, cx))
            .collect();
        self.variables.delete = None;
        self.variables.error = None;
        self.variables.revealed.clear();
        self.sync_variable_table(cx);
    }
    fn variable_draft(&self, cx: &App) -> Vec<(String, String, bool)> {
        self.variables.rows[self.variables.editing_environment]
            .iter()
            .map(|row| {
                (
                    row.name.read(cx).value().into(),
                    row.value.read(cx).value().into(),
                    row.kind
                        .read(cx)
                        .value()
                        .is_some_and(|value| value.as_ref() == "secret"),
                )
            })
            .collect()
    }
    pub(super) fn environment_dirty(&self, cx: &App) -> bool {
        let index = self.variables.editing_environment;
        let saved: Vec<_> = self
            .editor_environment(index)
            .variables
            .iter()
            .map(|v| (v.name.clone(), v.value.clone(), v.secret))
            .collect();
        let parent_dirty = self.variables.editing_collection.is_none()
            && self
                .variables
                .parent_inputs
                .get(index)
                .is_some_and(|input| input.parent != self.workspace.environments[index].variables.parent);
        self.variable_draft(cx) != saved
            || self.proxy.inputs[index].binding
                != self.workspace.environments[index].variables.proxy_id
            || parent_dirty
    }
    pub(super) fn has_unsaved_environment(&self, cx: &App) -> bool {
        self.workspace
            .environments
            .iter()
            .enumerate()
            .any(|(index, saved)| {
                let rows: Vec<_> = self.variables.rows[index]
                    .iter()
                    .map(|row| {
                        (
                            row.name.read(cx).value().to_owned(),
                            row.value.read(cx).value().to_owned(),
                            row.kind
                                .read(cx)
                                .value()
                                .is_some_and(|value| value.as_ref() == "secret"),
                        )
                    })
                    .collect();
                let variables: Vec<_> = self
                    .editor_environment(index)
                    .variables
                    .iter()
                    .map(|v| (v.name.clone(), v.value.clone(), v.secret))
                    .collect();
                let proxy = &self.proxy.inputs[index];
                let parent_dirty = self.variables.editing_collection.is_none()
                    && self
                        .variables
                        .parent_inputs
                        .get(index)
                        .is_some_and(|input| input.parent != saved.variables.parent);
                rows != variables || proxy.binding != saved.variables.proxy_id || parent_dirty
            })
    }
    pub(super) fn add_variable(&mut self, cx: &mut Context<Self>) {
        if self.variables.editing_environment == 0 && self.variables.editing_collection.is_none() {
            return;
        }
        let row = self.variable_input("", "", false, cx);
        self.variables.rows[self.variables.editing_environment].push(row);
        self.variables
            .search
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.variables.delete = None;
        self.sync_variable_table(cx);
        cx.notify();
    }
    /// Validate all editor drafts before changing saved workspace variables.
    pub(super) fn save_workspace_environment_drafts(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let editing = self.variables.editing_environment;
        let scope = self.variables.editing_collection.clone();
        let drafts = (|| {
            let mut drafts = Vec::new();
            for index in 0..self.workspace.environments.len() {
                self.variables.editing_environment = index;
                let mut environment = self.editor_environment(index);
                let result = environment.replace(&self.variable_draft(cx)).and_then(|_| {
                    if scope.is_none() {
                        self.validate_proxy_binding(index)?;
                        environment.proxy_id = self.proxy.inputs[index].binding.clone();
                        if let Some(parent_input) = self.variables.parent_inputs.get(index) {
                            environment.parent = parent_input.parent.clone();
                        }
                    }
                    Ok(())
                });
                result.map_err(|error| {
                    format!("请先修正环境“{}”：{error}", self.environment_name(index))
                })?;
                drafts.push(environment);
            }
            Ok::<_, String>(drafts)
        })();
        self.variables.editing_environment = editing;
        let drafts = drafts?;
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
        self.variables.error = None;
        self.reset_variable_rows(cx);
        let selected = self.selected_environment(cx);
        self.mcp_environment_options(selected, cx);
        Ok(())
    }
    pub(super) fn save_environment_variables(&mut self, cx: &mut Context<Self>) {
        let rows = self.variable_draft(cx);
        let index = self.variables.editing_environment;
        let scope = self.variables.editing_collection.clone();
        let next_parent = self
            .variables
            .parent_inputs
            .get(index)
            .map(|input| input.parent.clone())
            .unwrap_or_else(|| self.workspace.environments[index].variables.parent.clone());
        match self.validate_proxy_binding(index).and_then(|_| {
            if scope.is_none() && index != 0 {
                self.workspace
                    .set_environment_parent(index, next_parent.as_deref())?;
            }
            self.scoped_environment_mut(index, scope.as_deref())?
                .replace(&rows)
        }) {
            Ok(()) => {
                if scope.is_none() {
                    self.workspace.environments[index].variables.proxy_id =
                        self.proxy.inputs[index].binding.clone();
                }
                self.workspace.storage_dirty = true;
                self.sync_parent_binding_options(cx);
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
            Err(error) => self.variables.error = Some(error),
        }
        cx.notify();
    }
    pub(super) fn sync_variable_table(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let p = theme.palette();
        let environment = self.variables.editing_environment;
        let query = self.variables.search.read(cx).value().trim().to_lowercase();
        let rows = self.variables.rows[environment]
            .iter()
            .filter(|row| row.name.read(cx).value().to_lowercase().contains(&query))
            .map(|row| {
                let id = row.id;
                let name = row.name.clone();
                let expires_at = self
                    .editor_environment(environment)
                    .variables
                    .iter()
                    .find(|v| v.name == name.read(cx).value())
                    .and_then(|v| v.expires_at);
                let expiry_label = expires_at
                    .map(|expires| {
                        let time = chrono::DateTime::from_timestamp(expires, 0)
                            .map(|t| {
                                t.with_timezone(&chrono::Local)
                                    .format("%Y-%m-%d %H:%M:%S")
                                    .to_string()
                            })
                            .unwrap_or_else(|| expires.to_string());
                        if expires <= chrono::Utc::now().timestamp() {
                            format!("已过期 · {time}")
                        } else {
                            time
                        }
                    })
                    .unwrap_or_else(|| "不过期".into());
                let expiry_cell = TableCell::text(expiry_label);
                let name_cell = TableCell::custom(move || {
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .h(px(32.))
                        .font_family("Menlo")
                        .child(name.clone())
                });
                let value = row.value.clone();
                let empty = value.read(cx).value().is_empty();
                let secret = row
                    .kind
                    .read(cx)
                    .value()
                    .is_some_and(|value| value.as_ref() == "secret");
                let revealed = self.variables.revealed.contains(&(environment, id));
                let owner = cx.entity().downgrade();
                let value_cell = TableCell::custom(move || {
                    let mut cell = div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .font_family("Menlo");
                    if secret && !revealed {
                        cell = cell.child(
                            div()
                                .flex_1()
                                .text_size(px(12.))
                                .text_color(rgb(p.text_muted))
                                .child(if empty {
                                    "未填写"
                                } else {
                                    "••••••••••••"
                                }),
                        );
                    } else {
                        cell = cell.child(div().flex_1().min_w_0().child(value.clone()));
                    }
                    if secret {
                        let owner = owner.clone();
                        cell = cell.child(
                            IconButton::new(
                                if revealed { Icon::Shield } else { Icon::Eye },
                                "显示或隐藏变量值",
                            )
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.))
                            .flex_shrink_0()
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let _ = owner.update(cx, |this, cx| {
                                    if !this.variables.revealed.remove(&(environment, id)) {
                                        this.variables.revealed.insert((environment, id));
                                    }
                                    this.sync_variable_table(cx);
                                    cx.notify();
                                });
                            }),
                        );
                    }
                    cell
                });
                let kind = row.kind.clone();
                let type_cell = TableCell::custom(move || div().w_full().child(kind.clone()));
                let name = row.name.clone();
                let label = name.read(cx).value().to_owned();
                let open = self.variables.delete == Some((environment, id));
                let owner = cx.entity().downgrade();
                let actions = TableCell::custom(move || {
                    let copy_owner = owner.clone();
                    let name = name.clone();
                    let cancel_owner = owner.clone();
                    let confirm_owner = owner.clone();
                    let toggle_owner = owner.clone();
                    let content = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                            "删除 {}？",
                            if label.is_empty() {
                                "此变量"
                            } else {
                                &label
                            }
                        )))
                        .child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.text_muted))
                                .child("保存后，仍引用此变量的请求将无法发送。"),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("取消")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Mini)
                                        .theme(theme)
                                        .render()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = cancel_owner.update(cx, |this, cx| {
                                                this.variables.delete = None;
                                                this.sync_variable_table(cx);
                                                cx.notify();
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("确认删除")
                                        .kind(ButtonKind::Danger)
                                        .size(ButtonSize::Mini)
                                        .theme(theme)
                                        .render()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = confirm_owner.update(cx, |this, cx| {
                                                this.variables.rows[environment]
                                                    .retain(|row| row.id != id);
                                                this.variables.delete = None;
                                                this.sync_variable_table(cx);
                                                cx.notify();
                                            });
                                        }),
                                ),
                        );
                    let delete = Popover::new(
                        ("variable-delete-popover", id),
                        IconButton::new(Icon::Trash, "删除变量")
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.)),
                        content,
                    )
                    .theme(theme)
                    .width(260.)
                    .trigger_height(22.)
                    .open(open)
                    .on_open_change(move |open, _, cx| {
                        let _ = toggle_owner.update(cx, |this, cx| {
                            this.variables.delete = open.then_some((environment, id));
                            this.sync_variable_table(cx);
                            cx.notify();
                        });
                    });
                    div()
                        .w_full()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .child(
                            IconButton::new(Icon::Copy, "复制变量引用")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    let _ = copy_owner.update(cx, |this, cx| {
                                        let reference =
                                            format!("{{{{{}}}}}", name.read(cx).value());
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            reference.clone(),
                                        ));
                                        this.notice = format!("已复制 {reference}");
                                        cx.notify();
                                    });
                                }),
                        )
                        .child(delete)
                });
                TableRow::new(
                    format!("environment-{environment}-{id}"),
                    [name_cell, value_cell, type_cell, expiry_cell, actions],
                )
                .focus_handle(row.name.read(cx).focus_handle(cx))
            })
            .collect::<Vec<_>>();
        self.variables.table.update(cx, |table, cx| {
            table.set_theme(theme, cx);
            table.set_rows(rows, cx);
        });
        self.sync_file_variable_table(cx);
    }
    fn variable_scope_tabs(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut scopes = Vec::new();
        if self.workspace.environments.len() > 1 {
            scopes.push((None, SegmentOption::new("全局变量")));
        }
        scopes.extend(self.workspace.collections.iter().map(|collection| {
            (
                Some(collection.collection.clone()),
                SegmentOption::new(format!("集合变量 · {}", collection.collection)),
            )
        }));
        let selected = scopes
            .iter()
            .position(|(scope, _)| *scope == self.variables.editing_collection)
            .unwrap_or(usize::MAX);
        let options = scopes
            .iter()
            .map(|(_, option)| option.clone())
            .collect::<Vec<_>>();
        let owner = cx.entity().downgrade();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .id("variable-scope-scroll")
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        SegmentedControl::new(options)
                            .id("variable-scope-segments")
                            .selected(selected)
                            .theme(self.theme)
                            .on_change(move |index, _, cx| {
                                let Some((scope, _)) = scopes.get(index) else {
                                    return;
                                };
                                let _ = owner.update(cx, |this, cx| {
                                    if let Err(error) = this.set_variable_scope(scope.clone(), cx) {
                                        this.variables.error = Some(error);
                                    }
                                    cx.notify();
                                });
                            })
                            .render()
                            .whitespace_nowrap()
                            .flex_shrink_0(),
                    ),
            )
            .when(
                self.workspace.environments.len() > 1 && !self.workspace.collections.is_empty(),
                |tabs| {
                    tabs.child(
                        div()
                            .debug_selector(|| "variable-scope-hint".into())
                            .text_size(px(10.))
                            .text_color(rgb(self.theme.palette().text_muted))
                            .child("集合优先于全局，仅在所属集合生效"),
                    )
                },
            )
    }

    pub(super) fn begin_create_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_name
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.group_edit = Some(GroupEdit::CreateEnvironment);
        self.group_error = None;
        window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn add_file_variable(&mut self, cx: &mut Context<Self>) {
        let Some(collection) = self.variables.editing_collection.as_ref().and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| &c.collection == name)
        }) else {
            return;
        };
        if self.variables.pending_file.as_ref() == Some(&collection.id) {
            return;
        }
        let mut name = "upload".to_owned();
        let mut number = 2;
        while collection.file_variables.contains_key(&name) {
            name = format!("upload_{number}");
            number += 1;
        }
        self.variables.pending_file = Some(collection.id.clone());
        self.variables
            .file_name
            .update(cx, |input, cx| input.set_value(name, cx));
        self.sync_file_variable_table(cx);
        cx.notify();
    }

    fn sync_file_variable_table(&mut self, cx: &mut Context<Self>) {
        let theme = self.theme;
        let owner = cx.entity().downgrade();
        let mut rows = Vec::new();
        let collection = self.variables.editing_collection.as_ref().and_then(|name| {
            self.workspace
                .collections
                .iter()
                .find(|c| &c.collection == name)
        });
        if let Some(collection) = collection {
            let workspace_id = self.workspace.storage.workspace_id.clone();
            for (name, file) in &collection.file_variables {
                let (label, size, hash) = match file {
                    model::FileVariable::Local { path, size, sha256 } => (
                        path.to_string_lossy().into_owned(),
                        size.to_string(),
                        sha256.clone(),
                    ),
                    model::FileVariable::Unbound { .. } => {
                        ("选择本地文件".into(), "—".into(), "—".into())
                    }
                    model::FileVariable::Embedded(file) => {
                        let metadata = file.metadata().ok();
                        (
                            format!("{} · 旧版附件", file.name),
                            metadata.map_or("—".into(), |m| m.size.to_string()),
                            metadata.map_or("—".into(), |m| m.sha256.clone()),
                        )
                    }
                };
                let row_name = name.clone();
                let file = file.clone();
                let scope = (workspace_id.clone(), collection.id.clone());
                let file_owner = owner.clone();
                let icon = gpui_glint::components::ComposerReference::file(&label, false).icon();
                let value = TableCell::custom(move || {
                    let owner = file_owner.clone();
                    let scope = scope.clone();
                    let name = row_name.clone();
                    let previous = file.clone();
                    Button::new(label.clone())
                        .kind(ButtonKind::Tinted)
                        .icon(icon)
                        .size(ButtonSize::Mini)
                        .truncate_label()
                        .theme(theme)
                        .render()
                        .max_w_full()
                        .on_click(move |_, _, cx| {
                            let scope = scope.clone();
                            let name = name.clone();
                            let previous = previous.clone();
                            let _ = owner.update(cx, |_, cx| {
                                request_config_ui::choose_request_file(
                                    cx,
                                    model::FileVariable::select,
                                    move |this, result, cx| {
                                        this.update_collection_file(
                                            &scope.0,
                                            &scope.1,
                                            &name,
                                            Some(&previous),
                                            result,
                                            cx,
                                        );
                                    },
                                );
                            });
                        })
                });
                let scope = (workspace_id.clone(), collection.id.clone());
                let file = collection.file_variables[name].clone();
                let row_name = name.clone();
                let row_owner = owner.clone();
                let actions = TableCell::custom(move || {
                    let owner = row_owner.clone();
                    let scope = scope.clone();
                    let name = row_name.clone();
                    let previous = file.clone();
                    let checksum = format!("{{{{{name}.sha256}}}}");
                    div()
                        .flex()
                        .justify_end()
                        .gap_1()
                        .child(
                            IconButton::new(Icon::Copy, "复制校验值引用")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        checksum.clone(),
                                    ))
                                }),
                        )
                        .child(
                            IconButton::new(Icon::Trash, "移除文件变量")
                                .plain()
                                .theme(theme)
                                .render()
                                .size(px(22.))
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.update_collection_file(
                                            &scope.0,
                                            &scope.1,
                                            &name,
                                            Some(&previous),
                                            Ok(None),
                                            cx,
                                        );
                                    });
                                }),
                        )
                });
                rows.push(TableRow::new(
                    name.clone(),
                    [
                        TableCell::mono(name.clone()),
                        value,
                        TableCell::text(size),
                        TableCell::mono(hash),
                        actions,
                    ],
                ));
            }
            if self.variables.pending_file.as_ref() == Some(&collection.id) {
                let name = self.variables.file_name.clone();
                let scope = (workspace_id, collection.id.clone());
                let pick_owner = owner.clone();
                let value = TableCell::custom(move || {
                    let owner = pick_owner.clone();
                    let scope = scope.clone();
                    Button::new("选择文件")
                        .kind(ButtonKind::Tinted)
                        .icon(Icon::Upload)
                        .size(ButtonSize::Mini)
                        .theme(theme)
                        .render()
                        .on_click(move |_, _, cx| {
                            let scope = scope.clone();
                            let _ = owner.update(cx, |this, cx| {
                                let name =
                                    this.variables.file_name.read(cx).value().trim().to_owned();
                                if let Err(error) =
                                    EnvironmentVariables::default().save(None, &name, "", false)
                                {
                                    this.variables.error = Some(error);
                                    cx.notify();
                                    return;
                                }
                                request_config_ui::choose_request_file(
                                    cx,
                                    model::FileVariable::select,
                                    move |this, result, cx| {
                                        this.update_collection_file(
                                            &scope.0, &scope.1, &name, None, result, cx,
                                        );
                                    },
                                );
                            });
                        })
                });
                let actions = TableCell::custom(move || {
                    let owner = owner.clone();
                    div().flex().justify_end().child(
                        IconButton::new(Icon::Trash, "取消添加")
                            .plain()
                            .theme(theme)
                            .render()
                            .size(px(22.))
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.variables.pending_file = None;
                                    this.sync_file_variable_table(cx);
                                    cx.notify();
                                });
                            }),
                    )
                });
                rows.push(TableRow::new(
                    "new-file-variable",
                    [
                        TableCell::custom(move || div().w_full().child(name.clone())),
                        value,
                        TableCell::text(""),
                        TableCell::text(""),
                        actions,
                    ],
                ));
            }
        }
        self.variables.file_table.update(cx, |table, cx| {
            table.set_theme(theme, cx);
            table.set_rows(rows, cx);
        });
    }

    fn update_collection_file(
        &mut self,
        workspace_id: &str,
        collection_id: &str,
        name: &str,
        previous_file: Option<&model::FileVariable>,
        result: Result<Option<model::FileVariable>, String>,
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
            self.variables.error = Some(format!("文件变量 {name} 已发生变化，请重试"));
            cx.notify();
            return;
        }
        match result {
            Ok(Some(file)) => {
                collection.file_variables.insert(name.into(), file);
            }
            Ok(None) => {
                collection.file_variables.remove(name);
            }
            Err(error) => {
                self.variables.error = Some(error);
                cx.notify();
                return;
            }
        }
        if previous_file.is_none() {
            self.variables.pending_file = None;
        }
        self.variables.error = None;
        self.workspace.storage_dirty = true;
        self.sync_file_variable_table(cx);
        self.sync_reference_inputs(cx);
        self.sync_request_preview(cx);
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn environment_workspace(&self, cx: &mut Context<Self>) -> gpui::Div {
        let p = self.theme.palette();
        if self.workspace.environments.len() <= 1 && self.workspace.collections.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .debug_selector(|| "environment-empty".into())
                .text_color(rgb(p.text_muted))
                .child("暂无环境")
                .child(
                    Button::new("创建环境")
                        .theme(self.theme)
                        .render()
                        .debug_selector(|| "empty-create-environment".into())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.begin_create_environment(window, cx)
                        })),
                );
        }
        if self.variables.editing_environment == 0 && self.variables.editing_collection.is_none() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(p.text_muted))
                .child(if self.workspace.environments.len() <= 1 {
                    "选择任意集合来管理其变量，或创建请求环境。"
                } else {
                    "请选择环境来管理全局变量；集合变量可单独设置。"
                });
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
}

impl Workbench {
    fn environment_parent_binding(&self, index: usize) -> Option<gpui::Div> {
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

    fn environment_inherited_section(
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

    pub(super) fn environment_name(&self, index: usize) -> &str {
        self.workspace
            .environment(index)
            .map(|e| e.name.as_str())
            .unwrap_or("不使用环境")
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
        if let Some(editor) = &self.directory_settings {
            let collection = self
                .workspace
                .collections
                .get(editor.read(cx).collection)
                .map(|c| c.collection.as_str());
            let completions = self.environment_completions_for(cx, collection);
            editor.update(cx, |editor, cx| {
                editor.set_context(self.theme, completions, cx)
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

    pub(super) fn environment_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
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
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_size(px(10.))
                    .text_color(rgb(p.text_muted))
                    .child("全局当前环境")
                    .child(
                        div()
                            .mt_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(p.text))
                            .child(div().size(px(6.)).rounded_full().bg(rgb(p.accent)))
                            .child(self.environment_name(applied).to_owned()),
                    ),
            )
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    #[gpui::test]
    fn scoped_variables_edit_override_extract_and_persist_without_cross_collection_leaks(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scopes.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            for name in ["A", "B"] {
                host.workspace.collections.push(
                    RequestGroups::create_collection(name, &host.workspace.collections).unwrap(),
                );
            }
            host.current_collection = 0;
            host.add_request(cx);
            host.workspace
                .environments
                .push(crate::workspace_service::EnvironmentEntry {
                    name: "Dev".into(),
                    variables: Default::default(),
                });
            host.variables.rows.push(vec![]);
            host.add_proxy_input(cx);
            host.workspace.environments[1]
                .variables
                .save(None, "host", "https://global.test", false)
                .unwrap();
            host.workspace.environments[1]
                .variables
                .save(None, "token", "global-secret", true)
                .unwrap();
            host.scoped_environment_mut(1, Some("A"))
                .unwrap()
                .save(None, "host", "https://a.test", false)
                .unwrap();
            host.scoped_environment_mut(1, Some("A"))
                .unwrap()
                .save(None, "only_a", "A", false)
                .unwrap();
            host.reset_variable_rows(cx);
            host.page = crate::Page::Environments;
            host.variables.editing_environment = 1;
            host
        });
        host.update(window, |host, cx| {
            host.set_variable_scope(Some("B".into()), cx).unwrap();
            assert_eq!(host.current_collection, 0);
            assert_eq!(host.variables.editing_collection.as_deref(), Some("B"));
            host.set_variable_scope(Some("A".into()), cx).unwrap();
            assert_eq!(host.variables.editing_collection.as_deref(), Some("A"));
            assert_eq!(host.editor_environment(1).variables.len(), 2);
            host.variables.rows[1][0]
                .value
                .update(cx, |entry, cx| entry.set_value("https://unsaved.test", cx));
            assert_eq!(
                host.environment_values(1, Some("A")).0["host"],
                "https://a.test"
            );
            assert!(host.set_variable_scope(None, cx).is_err());
            host.save_environment_variables(cx);
            assert_eq!(
                host.environment_values(1, Some("A")).0["host"],
                "https://unsaved.test"
            );
            assert_eq!(
                host.environment_values(1, Some("B")).0["host"],
                "https://global.test"
            );
            assert!(
                !host
                    .environment_values(1, Some("B"))
                    .0
                    .contains_key("only_a")
            );
            host.set_variable_scope(None, cx).unwrap();
            // A response from A must still write A/Dev after the UI moves to B/no environment.
            host.current_collection = 1;
            host.add_request(cx);
            let draft = Draft {
                extractors: vec![Pair::new("token", "$.token", "")],
                ..Draft::default()
            };
            let response = HttpResponse {
                status: 200,
                headers: vec![],
                text: String::new(),
                bytes: 0,
                json: Some(serde_json::json!({"token":"local-secret"})),
            };
            host.apply_extractors(&draft, 1, "A", &response, cx)
                .unwrap();
            assert_eq!(
                host.environment_values(1, Some("A")).0["token"],
                "local-secret"
            );
            assert_eq!(
                host.environment_values(1, Some("B")).0["token"],
                "global-secret"
            );
            assert_eq!(
                host.workspace.environments[1].variables.values().0["token"],
                "global-secret"
            );
            let token = host.workspace.collections[0].environments["Dev"]
                .variables
                .iter()
                .find(|v| v.name == "token")
                .unwrap();
            assert!(token.secret);
            assert!(host.workspace.collections[1].environments.is_empty());
            let bad = Draft {
                extractors: vec![
                    Pair::new("token", "$.token", ""),
                    Pair::new("missing", "$.missing", ""),
                ],
                ..Draft::default()
            };
            assert!(host.apply_extractors(&bad, 1, "A", &response, cx).is_err());
            assert_eq!(
                host.environment_values(1, Some("A")).0["token"],
                "local-secret"
            );
            host.apply_extractors(&draft, 0, "A", &response, cx)
                .unwrap();
            assert!(
                host.workspace.environments[0]
                    .variables
                    .variables
                    .is_empty()
            );
            assert!(
                !host
                    .environment_values(0, Some("B"))
                    .0
                    .contains_key("token")
            );
            RequestGroups::rename_collection(
                0,
                "Renamed",
                &mut host.workspace.collections,
                &mut host.workspace.entries,
            )
            .unwrap();
            assert_eq!(host.environment_values(1, Some("Renamed")).0["only_a"], "A");
            let origin_id = host.workspace.collections[0].id.clone();
            host.workspace
                .collections
                .push(RequestGroups::create_collection("A", &host.workspace.collections).unwrap());
            host.apply_extractors_for_id(&draft, 1, &origin_id, &response, cx)
                .unwrap();
            assert!(host.workspace.collections[2].environments.is_empty());
            assert_eq!(
                host.environment_values(1, Some("Renamed")).0["token"],
                "local-secret"
            );

            host.persist(cx);
        });
        let mut store = storage::Store::open(&path).unwrap();
        let saved = store.load().unwrap();
        saved.validate().unwrap();
        assert_eq!(
            saved.collections[0].environments["Dev"].values().0["token"],
            "local-secret"
        );
        assert!(saved.collections[1].environments.is_empty());
        // Legacy collection JSON loads with an empty collection scope.
        let mut legacy = serde_json::to_value(&saved.collections[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("environments");
        legacy.as_object_mut().unwrap().remove("id");
        let legacy: RequestGroups = serde_json::from_value(legacy).unwrap();
        assert!(legacy.environments.is_empty());
    }

    #[gpui::test]
    fn parent_child_environments_inherit_complete_redact_and_persist(
        cx: &mut gpui::TestAppContext,
    ) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("parent-child.sqlite3");
        let (host, window) = cx.add_window_view(|_, cx| {
            Workbench::with_store(storage::Store::open(&path).unwrap(), cx)
        });
        host.update(window, |host, cx| {
            let call = |host: &mut Workbench, op: &str, args: serde_json::Value, cx: &mut Context<Workbench>| {
                host.mcp_call(&format!("glint_{op}"), args, cx).unwrap()
            };
            call(host, "environment_create", serde_json::json!({"name": "Base"}), cx);
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Base", "name": "base_url", "value": "https://base.example.com"}),
                cx,
            );
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Base", "name": "api_secret", "value": "top-secret", "secret": true}),
                cx,
            );
            call(
                host,
                "environment_create",
                serde_json::json!({"name": "Dev", "parent": "Base"}),
                cx,
            );
            call(
                host,
                "environment_variable_set",
                serde_json::json!({"environment": "Dev", "name": "service", "value": "im"}),
                cx,
            );
            call(host, "environment_select", serde_json::json!({"environment": "Dev"}), cx);

            let dev_idx = host.workspace.environment_index_by_name("Dev").unwrap();
            let select_options = host.environment_select_options();
            assert_eq!(select_options.len(), 2);
            assert_eq!(select_options[0].label.as_ref(), "不使用环境");
            assert_eq!(select_options[1].label.as_ref(), "Base");
            assert_eq!(select_options[1].children.len(), 1);
            assert_eq!(select_options[1].children[0].label.as_ref(), "Dev");
            assert_eq!(
                select_options[1].children[0].value.as_ref(),
                dev_idx.to_string()
            );
            let values = host.environment_values(dev_idx, None);
            assert_eq!(values.0["base_url"], "https://base.example.com");
            assert_eq!(values.0["api_secret"], "top-secret");
            assert_eq!(values.0["service"], "im");

            let completions = host.environment_completions_for(cx, None);
            assert!(
                completions
                    .iter()
                    .any(|item| item.expression == "base_url"
                        && item.description.contains("继承自 Base"))
            );

            let redacted = call(
                host,
                "environment_get",
                serde_json::json!({"environment": "Dev"}),
                cx,
            );
            assert_eq!(redacted["parent"], "Base");
            let inherited = redacted["inherited_variables"].as_array().unwrap();
            let secret_item = inherited
                .iter()
                .find(|item| item["name"] == "api_secret")
                .unwrap();
            assert_eq!(secret_item["source"], "Base");
            assert_eq!(secret_item["value"], "[REDACTED]");

            // Clearing and re-attaching parent via MCP
            call(
                host,
                "environment_parent_set",
                serde_json::json!({"environment": "Dev", "parent": null}),
                cx,
            );
            assert!(!host.environment_values(dev_idx, None).0.contains_key("base_url"));
            call(
                host,
                "environment_parent_set",
                serde_json::json!({"environment": "Dev", "parent": "Base"}),
                cx,
            );
            assert_eq!(
                host.environment_values(dev_idx, None).0["base_url"],
                "https://base.example.com"
            );
            host.persist(cx);
        });

        let mut store = storage::Store::open(&path).unwrap();
        let saved = store.load().unwrap();
        saved.validate().unwrap();
        let dev_idx = saved.environments.iter().position(|e| e == "Dev").unwrap();
        assert_eq!(saved.variables[dev_idx].parent.as_deref(), Some("Base"));
    }
}
