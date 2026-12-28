use super::*;
use crate::*;

impl Workbench {
    pub(crate) fn validate_proxy_binding(&self, index: usize) -> Result<(), String> {
        if let Some(id) = &self.variables.proxy_inputs[index].binding {
            if index == 0 {
                return Err("不使用环境时不能绑定代理".into());
            }
            if !self.workspace.proxies.iter().any(|p| &p.id == id) {
                return Err("绑定的代理不存在".into());
            }
        }
        Ok(())
    }

    pub(crate) fn effective_proxy(&self, index: usize) -> environment::ProxySettings {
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

    pub(crate) fn proxy_binding_options(&self) -> Vec<SelectOption> {
        std::iter::once(SelectOption::new("", "不使用代理"))
            .chain(
                self.workspace
                    .proxies
                    .iter()
                    .map(|p| SelectOption::new(p.id.clone(), p.name.clone())),
            )
            .collect()
    }

    pub(crate) fn sync_proxy_binding_options(&mut self, cx: &mut Context<Self>) {
        let options = self.proxy_binding_options();
        for input in &self.variables.proxy_inputs {
            input.select.update(cx, |select, cx| {
                select.set_options(options.clone(), cx);
                select.set_selected(Some(input.binding.clone().unwrap_or_default().into()), cx);
                select.close(cx);
            });
        }
    }
    pub(super) fn variable_input(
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
    pub(crate) fn reset_variable_rows(&mut self, cx: &mut Context<Self>) {
        while self.variables.proxy_inputs.len() < self.workspace.environments.len() {
            self.add_proxy_input(cx);
        }
        self.sync_parent_binding_options(cx);
        for index in 0..self.workspace.environments.len() {
            self.reset_environment_rows(index, cx);
        }
    }
    pub(crate) fn environment_select_options(&self) -> Vec<SelectOption> {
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
    pub(crate) fn parent_binding_options(&self, index: usize) -> Vec<SelectOption> {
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
    pub(crate) fn add_parent_input(&mut self, cx: &mut Context<Self>) {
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
    pub(crate) fn sync_parent_binding_options(&mut self, cx: &mut Context<Self>) {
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
    pub(crate) fn add_proxy_input(&mut self, cx: &mut Context<Self>) {
        let binding = self.workspace.environments[self.variables.proxy_inputs.len()]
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
                .variables
                .proxy_inputs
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
        self.variables.proxy_inputs.push(ProxyBindingInput {
            binding,
            select,
            _subscription: subscription,
        });
        while self.variables.parent_inputs.len() < self.variables.proxy_inputs.len()
            && self.variables.parent_inputs.len() < self.workspace.environments.len()
        {
            self.add_parent_input(cx);
        }
    }
    pub(crate) fn merge_extracted_variables(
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
    pub(crate) fn reset_environment_rows(&mut self, index: usize, cx: &mut Context<Self>) {
        self.variables.proxy_inputs[index].binding = self.workspace.environments[index]
            .variables
            .proxy_id
            .clone();
        let binding = self.variables.proxy_inputs[index].binding.clone().unwrap_or_default();
        self.variables.proxy_inputs[index].select.update(cx, |select, cx| {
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
    pub(super) fn variable_draft(&self, cx: &App) -> Vec<(String, String, bool)> {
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
    pub(crate) fn environment_dirty(&self, cx: &App) -> bool {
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
            || self.variables.proxy_inputs[index].binding
                != self.workspace.environments[index].variables.proxy_id
            || parent_dirty
    }
    pub(crate) fn has_unsaved_environment(&self, cx: &App) -> bool {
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
                let proxy = &self.variables.proxy_inputs[index];
                let parent_dirty = self.variables.editing_collection.is_none()
                    && self
                        .variables
                        .parent_inputs
                        .get(index)
                        .is_some_and(|input| input.parent != saved.variables.parent);
                rows != variables || proxy.binding != saved.variables.proxy_id || parent_dirty
            })
    }
    pub(crate) fn add_variable(&mut self, cx: &mut Context<Self>) {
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
    pub(crate) fn save_workspace_environment_drafts(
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
                        environment.proxy_id = self.variables.proxy_inputs[index].binding.clone();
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
        self.sync_proxy_bound_environments(cx);
        let selected = self.selected_environment(cx);
        self.mcp_environment_options(selected, cx);
        Ok(())
    }
    pub(crate) fn save_environment_variables(&mut self, cx: &mut Context<Self>) {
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
                        self.variables.proxy_inputs[index].binding.clone();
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
            Err(error) => self.variables.error = Some(error),
        }
        cx.notify();
    }

    pub(crate) fn begin_create_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.group_name
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.group_edit = Some(GroupEdit::CreateEnvironment);
        self.group_error = None;
        window.focus(&self.group_name.read(cx).focus_handle(cx), cx);
        cx.notify();
    }
}
