use super::*;
use crate::workspace_service;

impl EnvironmentView {
    pub(super) fn editor_environment(&self, index: usize) -> EnvironmentVariables {
        self.snapshot
            .editor_environment(index, self.editing_collection.as_deref())
    }

    pub(super) fn proxy_binding_options(&self) -> Vec<SelectOption> {
        std::iter::once(SelectOption::new("", "不使用代理"))
            .chain(
                self.snapshot
                    .proxies
                    .iter()
                    .map(|p| SelectOption::new(p.id.clone(), p.name.clone())),
            )
            .collect()
    }

    pub(crate) fn sync_proxy_binding_options(
        &mut self,
        proxies: Vec<environment::ProxyProfile>,
        cx: &mut Context<Self>,
    ) {
        self.snapshot.proxies = proxies;
        let options = self.proxy_binding_options();
        for input in &self.proxy_inputs {
            input.select.update(cx, |select, cx| {
                select.set_options(options.clone(), cx);
                select.set_selected(Some(input.binding.clone().unwrap_or_default().into()), cx);
                select.close(cx);
            });
        }
        cx.notify();
    }

    pub(super) fn parent_binding_options(&self, index: usize) -> Vec<SelectOption> {
        let mut options = vec![SelectOption::new("", "无（顶级环境）")];
        for (candidate, depth) in
            workspace_service::environment_tree_order(&self.snapshot.environments)
        {
            if candidate == index
                || workspace_service::is_environment_ancestor(
                    &self.snapshot.environments,
                    index,
                    candidate,
                )
            {
                continue;
            }
            let name = &self.snapshot.environments[candidate].name;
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
        let index = self.parent_inputs.len();
        let parent = self
            .snapshot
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
                .parent_inputs
                .iter()
                .position(|input| input.select == select)
            else {
                return;
            };
            let next = (!value.is_empty()).then(|| value.to_string());
            if let Some(ref parent_name) = next {
                let Some(parent_idx) = workspace_service::environment_index_by_name(
                    &this.snapshot.environments,
                    parent_name,
                ) else {
                    return;
                };
                if parent_idx == 0
                    || parent_idx == env_index
                    || workspace_service::is_environment_ancestor(
                        &this.snapshot.environments,
                        env_index,
                        parent_idx,
                    )
                {
                    return;
                }
            }
            this.parent_inputs[env_index].parent = next;
            select.update(cx, |select, cx| {
                select.set_selected(Some(value.clone()), cx)
            });
            this.error = None;
            cx.notify();
        });
        self.parent_inputs.push(ParentBindingInput {
            parent,
            select,
            _subscription: subscription,
        });
    }

    pub(crate) fn sync_parent_binding_options(
        &mut self,
        environments: Vec<crate::workspace_service::EnvironmentEntry>,
        sync_parents_from_snapshot: bool,
        cx: &mut Context<Self>,
    ) {
        self.snapshot.environments = environments;
        self.sync_parent_inputs_internal(sync_parents_from_snapshot, cx);
        cx.notify();
    }

    fn sync_parent_inputs_internal(
        &mut self,
        sync_parents_from_snapshot: bool,
        cx: &mut Context<Self>,
    ) {
        while self.parent_inputs.len() < self.snapshot.environments.len() {
            self.add_parent_input(cx);
        }
        self.parent_inputs
            .truncate(self.snapshot.environments.len());
        for index in 0..self.parent_inputs.len() {
            if sync_parents_from_snapshot {
                self.parent_inputs[index].parent =
                    self.snapshot.environments[index].variables.parent.clone();
            }
            let options = self.parent_binding_options(index);
            let selected = self.parent_inputs[index]
                .parent
                .clone()
                .unwrap_or_default();
            self.parent_inputs[index]
                .select
                .update(cx, |select, cx| {
                    select.set_options(options, cx);
                    select.set_selected(Some(selected.into()), cx);
                    select.close(cx);
                });
        }
    }

    pub(super) fn add_proxy_input(&mut self, cx: &mut Context<Self>) {
        let binding = self.snapshot.environments[self.proxy_inputs.len()]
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
                    .snapshot
                    .proxies
                    .iter()
                    .any(|p| p.id == value.as_ref())
            {
                return;
            }
            if let Some(input) = this
                .proxy_inputs
                .iter_mut()
                .find(|input| input.select == select)
            {
                input.binding = (!value.is_empty()).then(|| value.to_string());
                select.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                this.error = None;
                cx.notify();
            }
        });
        self.proxy_inputs.push(ProxyBindingInput {
            binding,
            select,
            _subscription: subscription,
        });
        while self.parent_inputs.len() < self.proxy_inputs.len()
            && self.parent_inputs.len() < self.snapshot.environments.len()
        {
            self.add_parent_input(cx);
        }
    }

    pub(super) fn variable_input(
        &mut self,
        name: &str,
        value: &str,
        secret: bool,
        cx: &mut Context<Self>,
    ) -> VariableInput {
        let id = self.next_row;
        self.next_row += 1;
        let name = entry(name, "变量名称", cx);
        let value = entry(value, "变量值", cx);
        let theme = self.theme;
        for field in [&name, &value] {
            field.update(cx, |entry, cx| entry.set_theme(theme, cx));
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
        for field in [&name, &value] {
            subscriptions.push(cx.observe(field, |this: &mut Self, _, cx| {
                this.error = None;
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
                this.revealed.clear();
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

    pub(crate) fn sync_snapshot(
        &mut self,
        snapshot: EnvironmentSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        while self.rows.len() < self.snapshot.environments.len() {
            self.rows.push(vec![]);
        }
        self.rows.truncate(self.snapshot.environments.len());
        while self.proxy_inputs.len() < self.snapshot.environments.len() {
            self.add_proxy_input(cx);
        }
        self.proxy_inputs
            .truncate(self.snapshot.environments.len());
        self.sync_parent_inputs_internal(false, cx);
        self.editing_environment = self
            .editing_environment
            .min(self.snapshot.environments.len().saturating_sub(1));
        self.sync_variable_table(cx);
        cx.notify();
    }

    pub(crate) fn reset_all(
        &mut self,
        snapshot: EnvironmentSnapshot,
        clear_scope: bool,
        reset_editing: bool,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        if clear_scope {
            self.editing_collection = None;
        }
        if reset_editing {
            self.editing_environment = 0;
        }
        self.rows.resize_with(self.snapshot.environments.len(), Vec::new);
        self.proxy_inputs.clear();
        self.parent_inputs.clear();
        while self.proxy_inputs.len() < self.snapshot.environments.len() {
            self.add_proxy_input(cx);
        }
        self.sync_parent_inputs_internal(true, cx);
        self.editing_environment = self
            .editing_environment
            .min(self.snapshot.environments.len().saturating_sub(1));
        for index in 0..self.snapshot.environments.len() {
            self.reset_environment_internal(index, cx);
        }
        cx.notify();
    }

    pub(crate) fn reset_environment(
        &mut self,
        index: usize,
        snapshot: EnvironmentSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        while self.rows.len() < self.snapshot.environments.len() {
            self.rows.push(vec![]);
        }
        while self.proxy_inputs.len() < self.snapshot.environments.len() {
            self.add_proxy_input(cx);
        }
        self.sync_parent_inputs_internal(false, cx);
        if index < self.snapshot.environments.len() {
            self.reset_environment_internal(index, cx);
        }
        cx.notify();
    }

    pub(crate) fn remove_environment(
        &mut self,
        index: usize,
        snapshot: EnvironmentSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        if index < self.rows.len() {
            self.rows.remove(index);
        }
        if index < self.proxy_inputs.len() {
            self.proxy_inputs.remove(index);
        }
        if index < self.parent_inputs.len() {
            self.parent_inputs.remove(index);
        }
        self.sync_parent_inputs_internal(true, cx);
        self.editing_environment = 0;
        self.sync_variable_table(cx);
        cx.notify();
    }

    fn reset_environment_internal(&mut self, index: usize, cx: &mut Context<Self>) {
        self.proxy_inputs[index].binding = self.snapshot.environments[index]
            .variables
            .proxy_id
            .clone();
        let binding = self.proxy_inputs[index]
            .binding
            .clone()
            .unwrap_or_default();
        self.proxy_inputs[index].select.update(cx, |select, cx| {
            select.set_selected(Some(binding.into()), cx);
            select.close(cx);
        });
        while self.parent_inputs.len() < self.snapshot.environments.len() {
            self.add_parent_input(cx);
        }
        if let Some(parent_input) = self.parent_inputs.get_mut(index) {
            parent_input.parent = self.snapshot.environments[index].variables.parent.clone();
            let selected = parent_input.parent.clone().unwrap_or_default();
            parent_input.select.update(cx, |select, cx| {
                select.set_selected(Some(selected.into()), cx);
                select.close(cx);
            });
        }
        let variables = self.editor_environment(index).variables;
        self.rows[index] = variables
            .iter()
            .map(|v| self.variable_input(&v.name, &v.value, v.secret, cx))
            .collect();
        self.delete = None;
        self.error = None;
        self.revealed.clear();
        self.sync_variable_table(cx);
    }

    pub(crate) fn merge_extracted(
        &mut self,
        index: usize,
        collection: &str,
        names: &[String],
        snapshot: EnvironmentSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.snapshot = snapshot;
        if self.editing_collection.as_deref() != Some(collection) {
            return;
        }
        let variables = self.editor_environment(index).variables;
        for variable in variables.iter().filter(|v| names.contains(&v.name)) {
            if let Some(row) = self.rows[index]
                .iter()
                .find(|row| row.name.read(cx).value() == variable.name)
            {
                row.value
                    .update(cx, |entry, cx| entry.set_value(variable.value.clone(), cx));
            } else {
                let row = self.variable_input(&variable.name, &variable.value, variable.secret, cx);
                self.rows[index].push(row);
            }
        }
        self.sync_variable_table(cx);
        cx.notify();
    }

    pub(crate) fn set_scope(
        &mut self,
        collection: Option<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.editing_collection == collection {
            return Ok(());
        }
        if self.has_unsaved(cx) {
            return Err("请先保存或放弃当前作用域的修改".into());
        }
        if collection.as_ref().is_some_and(|name| {
            !self
                .snapshot
                .collections
                .iter()
                .any(|c| &c.collection == name)
        }) {
            return Err("集合不存在".into());
        }
        self.editing_collection = collection;
        for index in 0..self.snapshot.environments.len() {
            self.reset_environment_internal(index, cx);
        }
        cx.notify();
        Ok(())
    }

    pub(super) fn variable_draft_for(&self, index: usize, cx: &App) -> Vec<(String, String, bool)> {
        self.rows[index]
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

    pub(crate) fn is_current_dirty(&self, cx: &App) -> bool {
        let index = self.editing_environment;
        if index >= self.snapshot.environments.len() {
            return false;
        }
        let saved: Vec<_> = self
            .editor_environment(index)
            .variables
            .iter()
            .map(|v| (v.name.clone(), v.value.clone(), v.secret))
            .collect();
        let parent_dirty = self.editing_collection.is_none()
            && self
                .parent_inputs
                .get(index)
                .is_some_and(|input| input.parent != self.snapshot.environments[index].variables.parent);
        self.variable_draft_for(index, cx) != saved
            || self.proxy_inputs[index].binding
                != self.snapshot.environments[index].variables.proxy_id
            || parent_dirty
    }

    pub(crate) fn has_unsaved(&self, cx: &App) -> bool {
        self.snapshot
            .environments
            .iter()
            .enumerate()
            .any(|(index, saved)| {
                let rows = self.variable_draft_for(index, cx);
                let variables: Vec<_> = self
                    .editor_environment(index)
                    .variables
                    .iter()
                    .map(|v| (v.name.clone(), v.value.clone(), v.secret))
                    .collect();
                let proxy = &self.proxy_inputs[index];
                let parent_dirty = self.editing_collection.is_none()
                    && self
                        .parent_inputs
                        .get(index)
                        .is_some_and(|input| input.parent != saved.variables.parent);
                rows != variables || proxy.binding != saved.variables.proxy_id || parent_dirty
            })
    }

    pub(crate) fn current_save_draft(&self, cx: &App) -> EnvironmentSaveDraft {
        let index = self.editing_environment;
        EnvironmentSaveDraft {
            index,
            scope: self.editing_collection.clone(),
            rows: self.variable_draft_for(index, cx),
            parent: self
                .parent_inputs
                .get(index)
                .map(|input| input.parent.clone())
                .unwrap_or_else(|| self.snapshot.environments[index].variables.parent.clone()),
            proxy_id: self.proxy_inputs[index].binding.clone(),
        }
    }

    pub(crate) fn all_save_drafts(&self, cx: &App) -> (Option<String>, Vec<EnvironmentSaveDraft>) {
        let scope = self.editing_collection.clone();
        let drafts = (0..self.snapshot.environments.len())
            .map(|index| EnvironmentSaveDraft {
                index,
                scope: scope.clone(),
                rows: self.variable_draft_for(index, cx),
                parent: self
                    .parent_inputs
                    .get(index)
                    .map(|input| input.parent.clone())
                    .unwrap_or_else(|| self.snapshot.environments[index].variables.parent.clone()),
                proxy_id: self.proxy_inputs[index].binding.clone(),
            })
            .collect();
        (scope, drafts)
    }

    pub(crate) fn add_variable(&mut self, cx: &mut Context<Self>) {
        if self.editing_environment == 0 && self.editing_collection.is_none() {
            return;
        }
        let row = self.variable_input("", "", false, cx);
        self.rows[self.editing_environment].push(row);
        self.search.update(cx, |entry, cx| entry.set_value("", cx));
        self.delete = None;
        self.sync_variable_table(cx);
        cx.notify();
    }
}
