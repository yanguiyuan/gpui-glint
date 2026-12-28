mod hosts_and_sidebar;
mod settings_view;
#[cfg(test)]
mod tests;

use super::*;

pub(super) struct State {
    pub(super) inputs: Vec<ProxyBindingInput>,
    pub(super) profile_inputs: Vec<ProxyInput>,
    pub(super) profile_names: Vec<Entity<TextEntry>>,
    pub(super) editing: usize,
    pub(super) tab: usize,
    pub(super) settings_scroll: gpui::ScrollHandle,
    pub(super) services: std::collections::HashMap<String, proxy_service::RunningProxy>,
    pub(super) captures:
        std::collections::HashMap<String, std::sync::Arc<proxy_service::CaptureStore>>,
    pub(super) capture_panel: Entity<proxy_capture_ui::CapturePanel>,
    pub(super) app_menu: bool,
    pub(super) browsers: Vec<proxy_service::browser::Browser>,
    pub(super) certificate_status: String,
    pub(super) certificate_task: Option<Task<()>>,
}

impl State {
    pub(super) fn new(storage: &storage::Store, cx: &mut Context<Workbench>) -> Self {
        Self {
            inputs: vec![],
            profile_inputs: vec![],
            profile_names: vec![],
            editing: 0,
            tab: 0,
            settings_scroll: gpui::ScrollHandle::new(),
            services: Default::default(),
            captures: Default::default(),
            capture_panel: cx.new(proxy_capture_ui::CapturePanel::new),
            app_menu: false,
            browsers: proxy_service::browser::discover(),
            certificate_status: proxy_listener_ui::certificate_status(storage),
            certificate_task: None,
        }
    }
}

pub(super) struct ProxyInput {
    pub(super) url: Entity<TextEntry>,
    enabled: bool,
    built_in: bool,
    skip_tls_verification: bool,
    pub(super) mappings: Vec<MappingInput>,
    pub(super) table: Entity<DataTable>,
    delete_mapping: Option<u64>,
    delete_profile: bool,
    hosts_menu_open: bool,
    pub(super) search: Entity<TextEntry>,
    _search_subscription: Subscription,
    _table_subscription: Subscription,
    _subscription: Subscription,
    pub(super) listener_port: Entity<TextEntry>,
    pub(super) allow_lan: bool,
    _listener_subscription: Subscription,
}
pub(super) struct MappingInput {
    id: u64,
    pub(super) name: Entity<TextEntry>,
    pub(super) value: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
}

impl MappingInput {
    fn draft(&self, cx: &App) -> environment::HostMapping {
        environment::HostMapping {
            domain: self.name.read(cx).value().trim().into(),
            ip: self.value.read(cx).value().trim().into(),
        }
    }
}

impl Workbench {
    pub(super) fn validate_proxy_binding(&self, index: usize) -> Result<(), String> {
        if let Some(id) = &self.proxy.inputs[index].binding {
            if index == 0 {
                return Err("不使用环境时不能绑定代理".into());
            }
            if !self.workspace.proxies.iter().any(|p| &p.id == id) {
                return Err("绑定的代理不存在".into());
            }
        }
        Ok(())
    }

    fn mapping_input(&mut self, domain: &str, ip: &str, cx: &mut Context<Self>) -> MappingInput {
        let id = self.variables.next_row;
        self.variables.next_row += 1;
        let name = Self::entry(domain, "api.example.com", cx);
        let value = Self::entry(ip, "127.0.0.1 或 ::1", cx);
        let mut subscriptions = vec![];
        for entry in [&name, &value] {
            entry.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
            let mut previous = entry.read(cx).value().to_owned();
            subscriptions.push(cx.observe(entry, move |this, entry, cx| {
                let value = entry.read(cx).value();
                if previous == value {
                    return;
                }
                previous = value.to_owned();
                this.variables.error = None;
                for index in 0..this.proxy.profile_inputs.len() {
                    if !this.proxy.profile_inputs[index]
                        .search
                        .read(cx)
                        .value()
                        .trim()
                        .is_empty()
                    {
                        this.sync_proxy_table(index, cx);
                    }
                }
                cx.notify();
            }));
        }
        MappingInput {
            id,
            name,
            value,
            _subscriptions: subscriptions,
        }
    }
    fn new_proxy_input(
        &mut self,
        saved: &environment::ProxySettings,
        cx: &mut Context<Self>,
    ) -> ProxyInput {
        let url = Self::entry(&saved.url, "http://127.0.0.1:7890", cx);
        url.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
        let subscription = cx.observe(&url, |this, _, cx| {
            this.variables.error = None;
            cx.notify();
        });
        let mappings = saved
            .mappings
            .iter()
            .map(|m| self.mapping_input(&m.domain, &m.ip, cx))
            .collect::<Vec<_>>();
        let theme = self.theme;
        let table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("域名", 220.).flexible(),
                    TableColumn::new("IP 地址", 200.),
                    TableColumn::new("", 38.),
                ],
                [],
            )
            .document()
            .compact()
            .max_height(420.)
            .theme(theme)
            .empty_row("暂无映射，添加一行或导入 Hosts 文本。")
            .add_row("添加映射")
        });
        let rows = self.proxy_table_rows(&mappings, table.entity_id(), None, cx);
        table.update(cx, |table, cx| table.set_rows(rows, cx));
        let search = Self::entry("", "搜索域名或 IP", cx);
        search.update(cx, |entry, cx| entry.set_theme(theme, cx));
        let search_table = table.clone();
        let mut previous_query = String::new();
        let search_subscription = cx.observe(&search, move |this, search, cx| {
            let query = search.read(cx).value().to_owned();
            if previous_query == query {
                return;
            }
            previous_query = query.clone();
            if let Some(index) = this
                .proxy
                .profile_inputs
                .iter()
                .position(|p| p.search == search)
            {
                this.sync_proxy_table(index, cx);
            }
            search_table.update(cx, |table, cx| table.set_search_query(query, cx));
            cx.notify();
        });
        let table_subscription = cx.subscribe(&table, |this, table, event, cx| {
            if let TableEvent::AddRow = event {
                if let Some(index) = this
                    .proxy
                    .profile_inputs
                    .iter()
                    .position(|p| p.table == table)
                {
                    this.proxy.profile_inputs[index]
                        .search
                        .update(cx, |entry, cx| entry.set_value("", cx));
                    let row = this.mapping_input("", "", cx);
                    this.proxy.profile_inputs[index].mappings.push(row);
                    this.sync_proxy_table(index, cx);
                    this.variables.error = None;
                    cx.notify();
                }
            }
        });
        let configured_port = if saved.listener.port == 0 {
            String::new()
        } else {
            saved.listener.port.to_string()
        };
        let listener_port = Self::entry(&configured_port, "自动分配", cx);
        listener_port.update(cx, |entry, cx| entry.set_theme(theme, cx));
        let listener_subscription = cx.observe(&listener_port, |this, _, cx| {
            this.variables.error = None;
            cx.notify();
        });
        ProxyInput {
            listener_port,
            _listener_subscription: listener_subscription,
            allow_lan: saved.listener.allow_lan,
            table,
            delete_mapping: None,
            delete_profile: false,
            hosts_menu_open: false,
            search,
            _search_subscription: search_subscription,
            _table_subscription: table_subscription,
            url,
            enabled: saved.enabled,
            built_in: saved.built_in,
            skip_tls_verification: saved.skip_tls_verification,
            mappings,
            _subscription: subscription,
        }
    }
    fn proxy_table_rows(
        &self,
        mappings: &[MappingInput],
        table_id: gpui::EntityId,
        delete_mapping: Option<u64>,
        cx: &Context<Self>,
    ) -> Vec<TableRow> {
        let theme = self.theme;
        mappings
            .iter()
            .map(|row| {
                let id = row.id;
                let name = row.name.clone();
                let value = row.value.clone();
                let owner = cx.entity().downgrade();
                let label = row.name.read(cx).value().to_owned();
                let open = delete_mapping == Some(id);
                let group = gpui::SharedString::from(format!("proxy-mapping-{id}"));
                TableRow::new(
                    group.clone(),
                    [
                        TableCell::custom(move || {
                            div()
                                .id(("proxy-domain-cell", id))
                                .debug_selector(move || format!("proxy-domain-cell-{id}"))
                                .w_full()
                                .min_w_0()
                                .h(px(32.))
                                .child(name.clone())
                        })
                        .search_input(row.name.clone(), cx),
                        TableCell::custom(move || {
                            div()
                                .id(("proxy-ip-cell", id))
                                .debug_selector(move || format!("proxy-ip-cell-{id}"))
                                .w_full()
                                .min_w_0()
                                .h(px(32.))
                                .child(value.clone())
                        })
                        .search_input(row.value.clone(), cx),
                        TableCell::custom(move || {
                            let toggle_owner = owner.clone();
                            let confirm_owner = owner.clone();
                            div().flex().justify_end().w_full().child(
                                pair_ui::delete_popover(
                                    format!("proxy-mapping-delete-{id}"),
                                    label.clone(),
                                    open,
                                    theme,
                                    move |open, _, cx| {
                                        let _ = toggle_owner.update(cx, |this, cx| {
                                            if let Some(index) = this
                                                .proxy
                                                .profile_inputs
                                                .iter()
                                                .position(|p| p.table.entity_id() == table_id)
                                            {
                                                this.proxy.profile_inputs[index].delete_mapping =
                                                    open.then_some(id);
                                                this.sync_proxy_table(index, cx);
                                                cx.notify();
                                            }
                                        });
                                    },
                                    move |_, _, cx| {
                                        let _ = confirm_owner.update(cx, |this, cx| {
                                            if let Some(index) = this
                                                .proxy
                                                .profile_inputs
                                                .iter()
                                                .position(|p| p.table.entity_id() == table_id)
                                            {
                                                if this.proxy.profile_inputs[index].delete_mapping
                                                    != Some(id)
                                                {
                                                    return;
                                                }
                                                this.proxy.profile_inputs[index]
                                                    .mappings
                                                    .retain(|row| row.id != id);
                                                this.proxy.profile_inputs[index].delete_mapping =
                                                    None;
                                                this.sync_proxy_table(index, cx);
                                                this.variables.error = None;
                                                cx.notify();
                                            }
                                        });
                                    },
                                )
                                .into_element()
                                .opacity(if open { 1. } else { 0. })
                                .group_hover(group.clone(), |s| s.opacity(1.)),
                            )
                        }),
                    ],
                )
                .focus_handle(row.name.read(cx).focus_handle(cx))
            })
            .collect()
    }
    pub(super) fn sync_proxy_table(&mut self, index: usize, cx: &mut Context<Self>) {
        let input = &self.proxy.profile_inputs[index];
        let rows = self.proxy_table_rows(
            &input.mappings,
            input.table.entity_id(),
            input.delete_mapping,
            cx,
        );
        input.table.update(cx, |table, cx| table.set_rows(rows, cx));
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
    pub(super) fn reset_proxy_profiles(&mut self, cx: &mut Context<Self>) {
        self.proxy.profile_inputs.clear();
        self.proxy.profile_names.clear();
        for profile in self.workspace.proxies.clone() {
            let input = self.new_proxy_input(&profile.settings, cx);
            self.proxy.profile_inputs.push(input);
            let name = Self::entry(&profile.name, "代理名称", cx);
            name.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
            self.proxy.profile_names.push(name);
        }
        self.proxy.editing = self
            .proxy
            .editing
            .min(self.workspace.proxies.len().saturating_sub(1));
        self.sync_proxy_binding_options(cx);
    }
    pub(super) fn profile_draft(
        &self,
        index: usize,
        cx: &App,
    ) -> Result<environment::ProxySettings, String> {
        let input = &self.proxy.profile_inputs[index];
        let configured_port = input.listener_port.read(cx).value().trim();
        let port = if configured_port.is_empty() {
            0
        } else {
            configured_port
                .parse()
                .map_err(|_| "监听端口须为 0–65535，留空或填 0 自动分配")?
        };
        Ok(environment::ProxySettings {
            listener: environment::ProxyListenerSettings {
                port,
                allow_lan: input.allow_lan,
            },
            enabled: input.enabled,
            built_in: input.built_in,
            url: input.url.read(cx).value().trim().into(),
            skip_tls_verification: input.skip_tls_verification,
            mappings: input.mappings.iter().map(|row| row.draft(cx)).collect(),
        })
    }
    pub(super) fn proxy_drafts(&self, cx: &App) -> Result<Vec<environment::ProxyProfile>, String> {
        let mut names = HashSet::new();
        self.workspace
            .proxies
            .iter()
            .enumerate()
            .map(|(index, saved)| {
                let name = self.proxy.profile_names[index]
                    .read(cx)
                    .value()
                    .trim()
                    .to_owned();
                if name.is_empty() || !names.insert(name.clone()) {
                    return Err("代理名称不能为空或重复".into());
                }
                let settings = self.profile_draft(index, cx)?;
                settings.validate()?;
                Ok(environment::ProxyProfile {
                    id: saved.id.clone(),
                    name,
                    settings,
                })
            })
            .collect()
    }
    pub(super) fn has_unsaved_proxies(&self, cx: &App) -> bool {
        self.workspace.proxies.iter().enumerate().any(|(i, p)| {
            self.proxy.profile_names[i].read(cx).value().trim() != p.name
                || self.profile_draft(i, cx).as_ref().ok() != Some(&p.settings)
        })
    }
    fn save_proxy_profile(&mut self, cx: &mut Context<Self>) {
        let index = self.proxy.editing;
        let name = self.proxy.profile_names[index]
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let result = self.profile_draft(index, cx).and_then(|settings| {
            settings.validate()?;
            if name.is_empty()
                || self
                    .workspace
                    .proxies
                    .iter()
                    .enumerate()
                    .any(|(i, p)| i != index && p.name == name)
            {
                return Err("代理名称不能为空或重复".into());
            }
            Ok(settings)
        });
        match result {
            Ok(settings) => {
                self.workspace.proxies[index].name = name;
                self.workspace.proxies[index].settings = settings;
                self.sync_proxy_binding_options(cx);
                self.variables.error = None;
                self.workspace.storage_dirty = true;
                self.persist(cx);
                self.notice = "代理已保存，所有绑定环境立即生效".into();
            }
            Err(error) => self.variables.error = Some(error),
        }
        cx.notify();
    }
    fn delete_proxy_profile(&mut self, cx: &mut Context<Self>) {
        let index = self.proxy.editing;
        let id = self.workspace.proxies.remove(index).id;
        self.proxy.services.remove(&id);
        self.proxy.captures.remove(&id);
        self.proxy.profile_inputs.remove(index);
        self.proxy.profile_names.remove(index);
        for env in &mut self.workspace.environments {
            if env.variables.proxy_id.as_ref() == Some(&id) {
                env.variables.proxy_id = None;
            }
        }
        for input in &mut self.proxy.inputs {
            if input.binding.as_ref() == Some(&id) {
                input.binding = None;
            }
        }
        self.proxy.editing = index.min(self.workspace.proxies.len().saturating_sub(1));
        self.sync_proxy_binding_options(cx);
        self.variables.error = None;
        self.workspace.storage_dirty = true;
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn proxy_binding_options(&self) -> Vec<SelectOption> {
        std::iter::once(SelectOption::new("", "不使用代理"))
            .chain(
                self.workspace
                    .proxies
                    .iter()
                    .map(|p| SelectOption::new(p.id.clone(), p.name.clone())),
            )
            .collect()
    }
    pub(super) fn sync_proxy_binding_options(&mut self, cx: &mut Context<Self>) {
        let options = self.proxy_binding_options();
        for input in &self.proxy.inputs {
            input.select.update(cx, |select, cx| {
                select.set_options(options.clone(), cx);
                select.set_selected(Some(input.binding.clone().unwrap_or_default().into()), cx);
                select.close(cx);
            });
        }
    }
}
