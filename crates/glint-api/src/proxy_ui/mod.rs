mod hosts_and_sidebar;
mod listener;
mod settings_view;
#[cfg(test)]
mod tests;

use super::*;
use gpui::EventEmitter;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) enum ProxyEvent {
    ProfilesChanged {
        profiles: Vec<environment::ProxyProfile>,
        notice: Option<String>,
    },
    ProfileDeleted {
        id: String,
        profiles: Vec<environment::ProxyProfile>,
    },
    Notice(String),
    Toast {
        message: String,
        kind: ToastKind,
    },
}

pub(crate) struct ProxyView {
    pub(super) theme: ThemePreset,
    pub(super) directory: PathBuf,
    pub(super) profiles: Vec<environment::ProxyProfile>,
    pub(super) bound_environments: HashMap<String, Vec<String>>,
    pub(super) profile_inputs: Vec<ProxyInput>,
    pub(super) profile_names: Vec<Entity<TextEntry>>,
    pub(super) editing: usize,
    pub(super) tab: usize,
    pub(super) settings_scroll: gpui::ScrollHandle,
    pub(super) services: HashMap<String, proxy_service::RunningProxy>,
    pub(super) captures: HashMap<String, Arc<proxy_service::CaptureStore>>,
    pub(super) capture_panel: Entity<proxy_capture_ui::CapturePanel>,
    pub(super) app_menu: bool,
    pub(super) browsers: Vec<proxy_service::browser::Browser>,
    pub(super) certificate_status: String,
    pub(super) certificate_task: Option<Task<()>>,
    pub(super) next_row: u64,
    pub(super) error: Option<String>,
}

impl EventEmitter<ProxyEvent> for ProxyView {}

impl Render for ProxyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.render_workspace(cx)
    }
}

pub(crate) struct ProxySidebar {
    view: Entity<ProxyView>,
    _subscription: Subscription,
}

impl ProxySidebar {
    pub(crate) fn new(view: Entity<ProxyView>, cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe(&view, |_, _, cx| cx.notify());
        Self {
            view,
            _subscription: subscription,
        }
    }
}

impl Render for ProxySidebar {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.view.update(cx, |view, cx| view.render_sidebar(cx))
    }
}

pub(super) struct ProxyInput {
    pub(super) url: Entity<TextEntry>,
    pub(super) enabled: bool,
    pub(super) built_in: bool,
    pub(super) skip_tls_verification: bool,
    pub(super) mappings: Vec<MappingInput>,
    pub(super) table: Entity<DataTable>,
    pub(super) delete_mapping: Option<u64>,
    pub(super) delete_profile: bool,
    pub(super) hosts_menu_open: bool,
    pub(super) search: Entity<TextEntry>,
    _search_subscription: Subscription,
    _table_subscription: Subscription,
    _subscription: Subscription,
    pub(super) listener_port: Entity<TextEntry>,
    pub(super) allow_lan: bool,
    _listener_subscription: Subscription,
}

pub(super) struct MappingInput {
    pub(super) id: u64,
    pub(super) name: Entity<TextEntry>,
    pub(super) value: Entity<TextEntry>,
    _subscriptions: Vec<Subscription>,
}

impl MappingInput {
    pub(super) fn draft(&self, cx: &App) -> environment::HostMapping {
        environment::HostMapping {
            domain: self.name.read(cx).value().trim().into(),
            ip: self.value.read(cx).value().trim().into(),
        }
    }
}

fn entry(value: &str, placeholder: &str, cx: &mut Context<ProxyView>) -> Entity<TextEntry> {
    cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
}

impl ProxyView {
    pub(crate) fn new(
        storage: &storage::Store,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> Self {
        let directory = listener::proxy_directory_for(storage);
        let certificate_status = listener::certificate_status_in(&directory.join("ca"));
        Self {
            theme,
            directory,
            profiles: vec![],
            bound_environments: HashMap::new(),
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
            certificate_status,
            certificate_task: None,
            next_row: 0,
            error: None,
        }
    }

    pub(crate) fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        self.theme = theme;
        for proxy in &self.profile_inputs {
            proxy
                .table
                .update(cx, |table, cx| table.set_theme(theme, cx));
            proxy.url.update(cx, |entry, cx| entry.set_theme(theme, cx));
            proxy
                .listener_port
                .update(cx, |entry, cx| entry.set_theme(theme, cx));
            proxy
                .search
                .update(cx, |entry, cx| entry.set_theme(theme, cx));
            for row in &proxy.mappings {
                row.name.update(cx, |entry, cx| entry.set_theme(theme, cx));
                row.value.update(cx, |entry, cx| entry.set_theme(theme, cx));
            }
        }
        for index in 0..self.profile_inputs.len() {
            self.sync_proxy_table(index, cx);
        }
        for name in &self.profile_names {
            name.update(cx, |entry, cx| entry.set_theme(theme, cx));
        }
        self.capture_panel
            .update(cx, |panel, cx| panel.set_theme(theme, cx));
        cx.notify();
    }

    pub(crate) fn reset_profiles(
        &mut self,
        profiles: Vec<environment::ProxyProfile>,
        bound_environments: HashMap<String, Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        self.profiles = profiles;
        self.bound_environments = bound_environments;
        self.profile_inputs.clear();
        self.profile_names.clear();
        for profile in self.profiles.clone() {
            let input = self.new_proxy_input(&profile.settings, cx);
            self.profile_inputs.push(input);
            let name = entry(&profile.name, "代理名称", cx);
            name.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
            self.profile_names.push(name);
        }
        self.editing = self.editing.min(self.profiles.len().saturating_sub(1));
        cx.notify();
    }

    pub(crate) fn set_bound_environments(
        &mut self,
        bound_environments: HashMap<String, Vec<String>>,
        cx: &mut Context<Self>,
    ) {
        self.bound_environments = bound_environments;
        cx.notify();
    }

    pub(crate) fn running_service(&self, id: &str) -> Option<&proxy_service::RunningProxy> {
        self.services.get(id)
    }

    pub(crate) fn select_editing(&mut self, index: usize, cx: &mut Context<Self>) {
        self.editing = index.min(self.profiles.len().saturating_sub(1));
        self.error = None;
        cx.notify();
    }

    pub(crate) fn certificate_busy(&self) -> bool {
        self.certificate_task.is_some()
    }

    pub(crate) fn stop_all_services(&mut self, cx: &mut Context<Self>) {
        self.services.clear();
        cx.notify();
    }

    pub(super) fn mapping_input(
        &mut self,
        domain: &str,
        ip: &str,
        cx: &mut Context<Self>,
    ) -> MappingInput {
        let id = self.next_row;
        self.next_row += 1;
        let name = entry(domain, "api.example.com", cx);
        let value = entry(ip, "127.0.0.1 或 ::1", cx);
        let mut subscriptions = vec![];
        for field in [&name, &value] {
            field.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
            let mut previous = field.read(cx).value().to_owned();
            subscriptions.push(cx.observe(field, move |this, field, cx| {
                let value = field.read(cx).value();
                if previous == value {
                    return;
                }
                previous = value.to_owned();
                this.error = None;
                for index in 0..this.profile_inputs.len() {
                    if !this.profile_inputs[index]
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

    pub(super) fn new_proxy_input(
        &mut self,
        saved: &environment::ProxySettings,
        cx: &mut Context<Self>,
    ) -> ProxyInput {
        let url = entry(&saved.url, "http://127.0.0.1:7890", cx);
        url.update(cx, |entry, cx| entry.set_theme(self.theme, cx));
        let subscription = cx.observe(&url, |this, _, cx| {
            this.error = None;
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
        let search = entry("", "搜索域名或 IP", cx);
        search.update(cx, |entry, cx| entry.set_theme(theme, cx));
        let search_table = table.clone();
        let mut previous_query = String::new();
        let search_subscription = cx.observe(&search, move |this, search, cx| {
            let query = search.read(cx).value().to_owned();
            if previous_query == query {
                return;
            }
            previous_query = query.clone();
            if let Some(index) = this.profile_inputs.iter().position(|p| p.search == search) {
                this.sync_proxy_table(index, cx);
            }
            search_table.update(cx, |table, cx| table.set_search_query(query, cx));
            cx.notify();
        });
        let table_subscription = cx.subscribe(&table, |this, table, event, cx| {
            if let TableEvent::AddRow = event {
                if let Some(index) = this.profile_inputs.iter().position(|p| p.table == table) {
                    this.profile_inputs[index]
                        .search
                        .update(cx, |entry, cx| entry.set_value("", cx));
                    let row = this.mapping_input("", "", cx);
                    this.profile_inputs[index].mappings.push(row);
                    this.sync_proxy_table(index, cx);
                    this.error = None;
                    cx.notify();
                }
            }
        });
        let configured_port = if saved.listener.port == 0 {
            String::new()
        } else {
            saved.listener.port.to_string()
        };
        let listener_port = entry(&configured_port, "自动分配", cx);
        listener_port.update(cx, |entry, cx| entry.set_theme(theme, cx));
        let listener_subscription = cx.observe(&listener_port, |this, _, cx| {
            this.error = None;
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
                                                .profile_inputs
                                                .iter()
                                                .position(|p| p.table.entity_id() == table_id)
                                            {
                                                this.profile_inputs[index].delete_mapping =
                                                    open.then_some(id);
                                                this.sync_proxy_table(index, cx);
                                                cx.notify();
                                            }
                                        });
                                    },
                                    move |_, _, cx| {
                                        let _ = confirm_owner.update(cx, |this, cx| {
                                            if let Some(index) = this
                                                .profile_inputs
                                                .iter()
                                                .position(|p| p.table.entity_id() == table_id)
                                            {
                                                if this.profile_inputs[index].delete_mapping
                                                    != Some(id)
                                                {
                                                    return;
                                                }
                                                this.profile_inputs[index]
                                                    .mappings
                                                    .retain(|row| row.id != id);
                                                this.profile_inputs[index].delete_mapping = None;
                                                this.sync_proxy_table(index, cx);
                                                this.error = None;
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
        let input = &self.profile_inputs[index];
        let rows = self.proxy_table_rows(
            &input.mappings,
            input.table.entity_id(),
            input.delete_mapping,
            cx,
        );
        input.table.update(cx, |table, cx| table.set_rows(rows, cx));
    }

    pub(crate) fn profile_draft(
        &self,
        index: usize,
        cx: &App,
    ) -> Result<environment::ProxySettings, String> {
        let input = &self.profile_inputs[index];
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

    pub(crate) fn proxy_drafts(&self, cx: &App) -> Result<Vec<environment::ProxyProfile>, String> {
        let mut names = HashSet::new();
        self.profiles
            .iter()
            .enumerate()
            .map(|(index, saved)| {
                let name = self.profile_names[index]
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

    pub(crate) fn has_unsaved_proxies(&self, cx: &App) -> bool {
        self.profiles.iter().enumerate().any(|(i, p)| {
            self.profile_names[i].read(cx).value().trim() != p.name
                || self.profile_draft(i, cx).as_ref().ok() != Some(&p.settings)
        })
    }

    pub(super) fn save_proxy_profile(&mut self, cx: &mut Context<Self>) {
        let index = self.editing;
        let name = self.profile_names[index]
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let result = self.profile_draft(index, cx).and_then(|settings| {
            settings.validate()?;
            if name.is_empty()
                || self
                    .profiles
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
                self.profiles[index].name = name;
                self.profiles[index].settings = settings;
                self.error = None;
                cx.emit(ProxyEvent::ProfilesChanged {
                    profiles: self.profiles.clone(),
                    notice: Some("代理已保存，所有绑定环境立即生效".into()),
                });
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    pub(super) fn delete_proxy_profile(&mut self, cx: &mut Context<Self>) {
        let index = self.editing;
        let id = self.profiles.remove(index).id;
        self.services.remove(&id);
        self.captures.remove(&id);
        self.bound_environments.remove(&id);
        self.profile_inputs.remove(index);
        self.profile_names.remove(index);
        self.editing = index.min(self.profiles.len().saturating_sub(1));
        self.error = None;
        cx.emit(ProxyEvent::ProfileDeleted {
            id,
            profiles: self.profiles.clone(),
        });
        cx.notify();
    }
}
