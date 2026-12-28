mod state_ops;
mod tables;
#[cfg(test)]
mod tests;
mod views;

use super::*;
use gpui::EventEmitter;
use std::rc::Rc;

#[derive(Clone, Default)]
pub(crate) struct EnvironmentSnapshot {
    pub(crate) workspace_id: String,
    pub(crate) selected_environment: usize,
    pub(crate) environments: Vec<crate::workspace_service::EnvironmentEntry>,
    pub(crate) collections: Vec<model::RequestGroups>,
    pub(crate) proxies: Vec<environment::ProxyProfile>,
}

impl EnvironmentSnapshot {
    pub(super) fn environment_name(&self, index: usize) -> &str {
        self.environments
            .get(index)
            .map(|e| e.name.as_str())
            .unwrap_or("不使用环境")
    }

    pub(super) fn editor_environment(
        &self,
        index: usize,
        editing_collection: Option<&str>,
    ) -> EnvironmentVariables {
        if let Some(name) = editing_collection {
            self.collections
                .iter()
                .find(|c| c.collection == name)
                .and_then(|c| c.environments.get(self.environment_name(index)))
                .cloned()
                .unwrap_or_default()
        } else {
            self.environments
                .get(index)
                .map(|e| e.variables.clone())
                .unwrap_or_default()
        }
    }
}

pub(crate) struct EnvironmentSaveDraft {
    pub(crate) index: usize,
    pub(crate) scope: Option<String>,
    pub(crate) rows: Vec<(String, String, bool)>,
    pub(crate) parent: Option<String>,
    pub(crate) proxy_id: Option<String>,
}

pub(crate) enum EnvironmentEvent {
    SaveCurrent,
    SelectGlobalEnvironment(usize),
    RequestCreateEnvironment,
    BackToRequests,
    UpdateCollectionFile {
        workspace_id: String,
        collection_id: String,
        name: String,
        previous: Option<model::FileVariable>,
        next: Option<model::FileVariable>,
    },
    Notice(String),
}

pub(crate) struct EnvironmentView {
    pub(super) theme: ThemePreset,
    pub(super) snapshot: EnvironmentSnapshot,
    pub(crate) editing_environment: usize,
    pub(crate) editing_collection: Option<String>,
    pub(super) revealed: HashSet<(usize, u64)>,
    pub(super) delete: Option<(usize, u64)>,
    pub(super) search: Entity<TextEntry>,
    pub(super) file_name: Entity<TextEntry>,
    pub(super) pending_file: Option<String>,
    pub(super) file_table: Entity<DataTable>,
    pub(crate) error: Option<String>,
    pub(crate) rows: Vec<Vec<VariableInput>>,
    pub(crate) parent_inputs: Vec<ParentBindingInput>,
    pub(crate) proxy_inputs: Vec<ProxyBindingInput>,
    pub(super) table: Entity<DataTable>,
    pub(super) next_row: u64,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<EnvironmentEvent> for EnvironmentView {}

impl Render for EnvironmentView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_workspace(cx)
    }
}

pub(crate) struct EnvironmentSidebar {
    view: Entity<EnvironmentView>,
    _subscription: Subscription,
}

impl EnvironmentSidebar {
    pub(crate) fn new(view: Entity<EnvironmentView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _subscription: subscription,
        }
    }
}

impl Render for EnvironmentSidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.render_sidebar(cx))
    }
}

pub(crate) struct ParentBindingInput {
    pub(crate) parent: Option<String>,
    pub(super) select: Entity<Select>,
    _subscription: Subscription,
}

pub(crate) struct ProxyBindingInput {
    pub(crate) binding: Option<String>,
    pub(super) select: Entity<Select>,
    _subscription: Subscription,
}

#[derive(Clone)]
pub(crate) struct VariableInput {
    pub(super) id: u64,
    pub(crate) name: Entity<TextEntry>,
    pub(crate) value: Entity<TextEntry>,
    pub(crate) kind: Entity<Select>,
    _subscriptions: Rc<Vec<Subscription>>,
}

pub(super) fn entry(
    value: &str,
    placeholder: &str,
    cx: &mut Context<EnvironmentView>,
) -> Entity<TextEntry> {
    cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
}

impl EnvironmentView {
    pub(crate) fn new(
        snapshot: EnvironmentSnapshot,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        let environment_count = snapshot.environments.len();
        let search = entry("", "搜索变量名称…", cx);
        let file_name = entry("", "文件变量名（默认 upload）", cx);
        search.update(cx, |e, cx| e.set_theme(theme, cx));
        file_name.update(cx, |e, cx| e.set_theme(theme, cx));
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
            .theme(theme)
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
            .theme(theme)
            .empty_row("暂无文件变量。")
            .add_row("添加一行")
        });
        let subscriptions = vec![
            cx.observe(&search, |this: &mut Self, _, cx| {
                this.sync_variable_table(cx);
                cx.notify();
            }),
            cx.subscribe(&table, |this: &mut Self, _, event: &TableEvent, cx| {
                if let TableEvent::AddRow = event {
                    this.add_variable(cx);
                }
            }),
            cx.subscribe(&file_table, |this: &mut Self, _, event: &TableEvent, cx| {
                if let TableEvent::AddRow = event {
                    this.add_file_variable(cx);
                }
            }),
        ];
        Self {
            theme,
            snapshot,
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
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        self.search.update(cx, |e, cx| e.set_theme(theme, cx));
        self.file_name.update(cx, |e, cx| e.set_theme(theme, cx));
        for row in self.rows.iter().flatten() {
            row.name.update(cx, |e, cx| e.set_theme(theme, cx));
            row.value.update(cx, |e, cx| e.set_theme(theme, cx));
            row.kind.update(cx, |s, cx| s.set_theme(theme, cx));
        }
        for input in &self.proxy_inputs {
            input.select.update(cx, |s, cx| s.set_theme(theme, cx));
        }
        for input in &self.parent_inputs {
            input.select.update(cx, |s, cx| s.set_theme(theme, cx));
        }
        self.sync_variable_table(cx);
        cx.notify();
    }

    pub(crate) fn set_selected_environment(&mut self, index: usize, cx: &mut Context<Self>) {
        self.snapshot.selected_environment = index;
        cx.notify();
    }

    pub(crate) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn clear_pending_file(&mut self, cx: &mut Context<Self>) {
        self.pending_file = None;
        cx.notify();
    }

    pub(crate) fn select_editing_environment(
        &mut self,
        index: usize,
        reset_transient: bool,
        cx: &mut Context<Self>,
    ) {
        self.editing_environment = index.min(self.snapshot.environments.len().saturating_sub(1));
        if reset_transient {
            self.revealed.clear();
            self.delete = None;
            self.error = None;
            self.search.update(cx, |entry, cx| entry.set_value("", cx));
        }
        self.sync_variable_table(cx);
        cx.notify();
    }

    pub(crate) fn rename_editing_collection(
        &mut self,
        old: &str,
        next: &str,
        cx: &mut Context<Self>,
    ) {
        if self.editing_collection.as_deref() == Some(old) {
            self.editing_collection = Some(next.to_owned());
            cx.notify();
        }
    }

    pub(crate) fn clear_proxy_binding(&mut self, proxy_id: &str, cx: &mut Context<Self>) {
        for input in &mut self.proxy_inputs {
            if input.binding.as_deref() == Some(proxy_id) {
                input.binding = None;
            }
        }
        cx.notify();
    }

    pub(crate) fn editing_environment_index(&self) -> usize {
        self.editing_environment
    }

    pub(crate) fn editing_collection(&self) -> Option<&str> {
        self.editing_collection.as_deref()
    }

    pub(crate) fn mcp_editor_json(&self, index: usize, cx: &App) -> serde_json::Value {
        let rows = self.rows[index]
            .iter()
            .map(|row| {
                serde_json::json!({
                    "name": row.name.read(cx).value(),
                    "value": row.value.read(cx).value(),
                    "secret": row.kind.read(cx).value().is_some_and(|kind| kind.as_ref() == "secret")
                })
            })
            .collect::<Vec<_>>();
        let binding = &self.proxy_inputs[index].binding;
        let proxy = binding
            .as_ref()
            .and_then(|id| self.snapshot.proxies.iter().find(|p| &p.id == id))
            .map(|p| p.settings.clone())
            .unwrap_or_default();
        serde_json::json!({"variables": rows, "proxy_id": binding, "proxy": proxy})
    }
}
