mod state_ops;
mod tables;
#[cfg(test)]
mod tests;
mod views;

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
    pub(super) proxy_inputs: Vec<ProxyBindingInput>,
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
                proxy_inputs: Vec::new(),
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
        let binding = &self.variables.proxy_inputs[index].binding;
        let proxy = binding
            .as_ref()
            .and_then(|id| self.workspace.proxies.iter().find(|p| &p.id == id))
            .map(|p| p.settings.clone())
            .unwrap_or_default();
        serde_json::json!({"variables":rows,"proxy_id":binding,"proxy":proxy})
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
}
