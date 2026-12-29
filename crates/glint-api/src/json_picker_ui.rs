use super::json_path::{self, JsonNode};
use super::*;
use gpui::EventEmitter;
use std::sync::Arc;

pub(super) enum ExtractorCellEvent {
    PickJsonPath(usize),
}

pub(super) struct ExtractorCell {
    row: usize,
    key: Entity<TextEntry>,
    value: Entity<TextEntry>,
    response_json: Option<Arc<serde_json::Value>>,
    secret_names: Arc<HashSet<String>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ExtractorCellEvent> for ExtractorCell {}

impl ExtractorCell {
    pub fn new(
        row: usize,
        key: Entity<TextEntry>,
        value: Entity<TextEntry>,
        response_json: Option<Arc<serde_json::Value>>,
        secret_names: Arc<HashSet<String>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = vec![
            cx.observe(&key, |_, _, cx| cx.notify()),
            cx.observe(&value, |_, _, cx| cx.notify()),
        ];
        Self {
            row,
            key,
            value,
            response_json,
            secret_names,
            _subscriptions: subscriptions,
        }
    }

    pub fn set_context(
        &mut self,
        response_json: Option<Arc<serde_json::Value>>,
        secret_names: Arc<HashSet<String>>,
        cx: &mut Context<Self>,
    ) {
        self.response_json = response_json;
        self.secret_names = secret_names;
        cx.notify();
    }
}

impl Render for ExtractorCell {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let path = self.value.read(cx).value();
        let name = self.key.read(cx).value();
        let sensitive = json_path::is_sensitive_name(name, path) || self.secret_names.contains(name);
        let description = json_path::preview(self.response_json.as_deref(), path, sensitive);
        let theme = gpui_glint::theme::active_theme(cx);
        let row_index = self.row;
        div()
            .group("extractor-path")
            .debug_selector(move || format!("extractor-jsonpath-{row_index}"))
            .w_full()
            .min_w_0()
            .h(px(26.))
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().h_full().child(self.value.clone()))
            .child(
                div()
                    .max_w(px(140.))
                    .min_w_0()
                    .text_size(px(10.))
                    .text_color(rgb(theme.palette().text_muted))
                    .truncate()
                    .child(description),
            )
            .child(
                IconButton::new(Icon::Compass, "从响应选取 JSONPath")
                    .plain()
                    .theme(theme)
                    .render()
                    .size(px(22.))
                    .flex_shrink_0()
                    .debug_selector(move || format!("pick-jsonpath-{row_index}"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.stop_propagation();
                        cx.emit(ExtractorCellEvent::PickJsonPath(row_index));
                    })),
            )
    }
}

impl Workbench {
    pub(super) fn extractor_secret_names(&self, cx: &App) -> Arc<HashSet<String>> {
        let selected_env = self.selected_environment(cx);
        let mut names = HashSet::new();
        for env_idx in self.workspace.environment_chain(selected_env) {
            if let Some(env) = self.workspace.environments.get(env_idx) {
                for var in &env.variables.variables {
                    if var.secret {
                        names.insert(var.name.clone());
                    }
                }
            }
        }
        if let Some(collection) = self
            .workspace
            .request(self.active)
            .and_then(|r| {
                self.workspace
                    .collections
                    .iter()
                    .find(|c| c.collection == r.collection)
            })
        {
            for env_idx in self.workspace.environment_chain(selected_env) {
                if let Some(env) = collection.environments.get(self.environment_name(env_idx)) {
                    for var in &env.variables {
                        if var.secret {
                            names.insert(var.name.clone());
                        }
                    }
                }
            }
        }
        Arc::new(names)
    }

    pub(super) fn sync_extractor_cells(&self, cx: &mut Context<Self>) {
        let response_json = self.response_json.clone().map(Arc::new);
        let secret_names = self.extractor_secret_names(cx);
        self.request_config.update(cx, |cfg, cx| {
            cfg.sync_extractor_cells(response_json, secret_names, cx);
        });
    }

    pub(super) fn start_json_pick(&mut self, row: usize, cx: &mut Context<Self>) {
        if row >= self.request_config.read(cx).extractors.len() {
            return;
        }
        if self.response_json.is_none() {
            self.request_error_toast(
                "无法选取 JSONPath",
                self.environment_name(self.selected_environment(cx))
                    .to_owned()
                    .as_str(),
                "请先发送请求获得 JSON 响应",
                cx,
            );
            return;
        }
        self.response_view.update(cx, |panel, _| {
            panel.response_tab = 0;
            panel.pretty = true;
            panel.show_response_search = false;
        });
        self.update_response(cx);
        let began = self
            .response_view
            .update(cx, |panel, cx| panel.begin_json_pick(row, cx));
        if !began {
            let environment = self
                .environment_name(self.selected_environment(cx))
                .to_owned();
            self.request_error_toast(
                "无法选取 JSONPath",
                &environment,
                "响应字段过多，暂不支持交互选取，请手动填写 JSONPath",
                cx,
            );
            return;
        }
        self.pending_focus_root = true;
        cx.notify();
    }

    pub(crate) fn assign_json_node(
        &mut self,
        node: &JsonNode,
        target: Option<usize>,
        window: Option<gpui::AnyWindowHandle>,
        cx: &mut Context<Self>,
    ) {
        if self.workspace.is_empty() {
            return;
        }
        let focus = self
            .request_config
            .update(cx, |cfg, cx| cfg.assign_json_node(node, target, cx));
        self.response_view.update(cx, |panel, cx| {
            panel.cancel_json_pick(cx);
            panel.json_menu = None;
        });
        self.workspace.storage_dirty = true;
        self.sync_reference_inputs(cx);
        if let Some(handle) = window {
            cx.defer(move |cx| {
                let _ = cx.update_window(handle, |_, window, cx| window.focus(&focus, cx));
            });
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent};
    use serde_json::json;

    #[gpui::test]
    fn native_response_pick_context_menu_preview_and_persistence(cx: &mut gpui::TestAppContext) {
        struct Panel(Entity<Workbench>);
        impl Render for Panel {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let host = self.0.clone();
                div()
                    .w(px(900.))
                    .h(px(690.))
                    .flex()
                    .flex_col()
                    .child(host.update(cx, |host, cx| host.configuration(cx)))
                    .child(host.update(cx, |host, cx| host.response_panel(cx)))
            }
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspace.sqlite3");
        let host = cx.new(|cx| {
            let mut host = Workbench::with_store(storage::Store::open(&path).unwrap(), cx);
            host.group_edit = Some(GroupEdit::CreateCollection);
            host.group_name
                .update(cx, |entry, cx| entry.set_value("API", cx));
            host.save_group(cx);
            host.add_request(cx);
            let value = json!({"access_token":"private-token", "expires_in":7199});
            host.response_data = Some(HttpResponse {
                status: 200,
                headers: vec![],
                text: value.to_string(),
                bytes: 64,
                json: Some(value.clone()),
            });
            host.response_json = Some(value);
            host.update_response(cx);
            host.request_config.update(cx, |cfg, cx| {
                cfg.config = 6;
                let input = cfg.extractor_input(&Pair::new("", "", ""), cx);
                cfg.extractors.push(input);
            });
            host.sync_pair_tables(cx);
            host
        });
        let (_, window) = cx.add_window_view(|_, _| Panel(host.clone()));
        let cell = window.debug_bounds("extractor-jsonpath-0").unwrap();
        window.simulate_event(MouseMoveEvent {
            position: cell.center(),
            ..Default::default()
        });
        let pick = window.debug_bounds("pick-jsonpath-0").unwrap();
        window.simulate_click(pick.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(host.response_view.read(cx).json_pick, Some(0))
        });
        let source = window.debug_bounds("json-response-source").unwrap();
        let field = point(source.left() + px(110.), source.top() + px(31.));
        window.simulate_event(MouseMoveEvent {
            position: field,
            ..Default::default()
        });
        host.update(window, |host, cx| {
            assert!(
                host.response_view.read(cx).json_hover.is_some(),
                "pointer must hit a painted source node"
            )
        });
        window.simulate_click(field, gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert!(host.response_view.read(cx).json_pick.is_none());
            let row = &host.request_config.read(cx).extractors[0];
            assert_eq!(row.value.read(cx).value(), "$.access_token");
            assert_eq!(row.key.read(cx).value(), "access_token");
            let key = row.key.clone();
            key.update(cx, |entry, cx| entry.set_value("custom_token", cx));
        });
        // Picking again preserves the custom variable name; cancellation never changes the rule.
        let cell = window.debug_bounds("extractor-jsonpath-0").unwrap();
        window.simulate_event(MouseMoveEvent {
            position: cell.center(),
            ..Default::default()
        });
        let pick = window.debug_bounds("pick-jsonpath-0").unwrap();
        window.simulate_click(pick.center(), gpui::Modifiers::default());
        let cancel = window.debug_bounds("cancel-json-pick").unwrap();
        window.simulate_click(cancel.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert!(host.response_view.read(cx).json_pick.is_none());
            assert_eq!(
                host.request_config.read(cx).extractors[0]
                    .key
                    .read(cx)
                    .value(),
                "custom_token"
            );
        });
        window.simulate_event(MouseMoveEvent {
            position: cell.center(),
            ..Default::default()
        });
        let pick = window.debug_bounds("pick-jsonpath-0").unwrap();
        window.simulate_click(pick.center(), gpui::Modifiers::default());
        window.simulate_click(field, gpui::Modifiers::default());
        host.update(window, |host, cx| {
            assert_eq!(
                host.request_config.read(cx).extractors[0]
                    .key
                    .read(cx)
                    .value(),
                "custom_token"
            )
        });
        // Right-click on the second field, then add a rule through the actual menu.
        let second = point(source.left() + px(110.), source.top() + px(52.));
        window.simulate_event(MouseDownEvent {
            position: second,
            button: MouseButton::Right,
            ..Default::default()
        });
        let add = window.debug_bounds("add-json-extractor").unwrap();
        window.simulate_click(add.center(), gpui::Modifiers::default());
        host.update(window, |host, cx| {
            let extractors = &host.request_config.read(cx).extractors;
            assert_eq!(extractors.len(), 2);
            assert_eq!(extractors[0].key.read(cx).value(), "custom_token");
            assert_eq!(extractors[1].value.read(cx).value(), "$.expires_in");
            assert_eq!(extractors[1].key.read(cx).value(), "expires_in");
            host.persist(cx);
        });
        let saved = storage::Store::open(&path).unwrap().load().unwrap();
        assert_eq!(saved.requests[0].draft.extractors.len(), 2);
        assert_eq!(saved.requests[0].draft.extractors[0].key, "custom_token");
        assert!(
            saved.variables[0].variables.is_empty(),
            "picking must only configure a rule"
        );
    }
}
