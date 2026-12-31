//! Root API entity, construction, and workspace initialization.

use super::*;

pub(super) enum GroupEdit {
    CreateCollection,
    RenameCollection(String),
    CreateEnvironment,
    Create(String),
    Rename(String),
}
/// 标签页右键菜单的批量关闭方式。
pub(super) enum TabCloseMode {
    /// 只保留被点击的标签
    Others,
    /// 保留被点击标签及其右侧标签
    Left,
    /// 保留被点击标签及其左侧标签
    Right,
}
pub(super) use crate::workspace_service::TraceEntry;
pub(crate) struct PairInput {
    pub(crate) enabled: bool,
    pub(crate) key: Entity<TextEntry>,
    pub(crate) value: Entity<TextEntry>,
    pub(crate) note: Entity<TextEntry>,
    pub(crate) expires_in: Entity<TextEntry>,
}
/// Lightweight read-only summary of a saved API request for workbench dock tool windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiRequestSummary {
    pub workspace: String,
    pub request_id: String,
    pub name: String,
    pub collection: String,
    pub method: String,
    pub url: String,
}

/// Lightweight read-only summary of a recent API execution record for workbench dock tool windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiHistorySummary {
    pub workspace: String,
    pub request_id: String,
    pub name: String,
    pub method: String,
    pub url: String,
    pub status_label: String,
    pub time: String,
}

type WorkspaceGuard = Box<dyn Fn(&App) -> Result<(), String>>;

/// Host-owned lifecycle rules survive replacement of the API workspace.
pub(super) struct HostPolicy {
    pub(super) workspace_guard: Option<WorkspaceGuard>,
    owns_vault: bool,
}

/// API feature shared by the desktop host and standalone client.
pub struct ApiView {
    pub(super) workspace: crate::workspace_service::ApiWorkspace,
    pub(super) page: crate::Page,
    pub(super) host_policy: HostPolicy,
    pub(super) host_shell: Option<gpui_glint::components::ShellRenderer>,
    pub(super) plugin_host: Entity<glint_plugin_host::PluginHost>,
    pub(super) plugin_workspace: Entity<glint_plugin_host::PluginWorkspace>,
    pub(super) request_editors: HashMap<String, request_window::SharedRequest>,
    pub(super) request_binding: Option<request_window::Binding>,
    pub(super) directory_settings: Option<Entity<directory_ui::DirectorySettings>>,
    pub(super) directory_subscription: Option<Subscription>,
    pub(super) activity_panel: Entity<activity_ui::ActivityPanel>,
    pub(super) toasts: Entity<ToastHost>,
    pub(super) update: Entity<update_ui::UpdatePanel>,
    pub(super) workspaces: Entity<workspace_ui::WorkspaceDialog>,
    pub(super) workspace_transfer: Entity<workspace_transfer_ui::WorkspaceTransferDialog>,
    pub(super) workspace_transfer_task: Option<Task<()>>,
    pub(super) pending_focus_root: bool,
    pub(super) autosave_task: Option<Task<()>>,
    pub(super) focus: FocusHandle,
    pub(super) preferred_light_theme: ThemePreset,
    pub(super) preferred_dark_theme: ThemePreset,

    pub(super) vault: glint_platform::vault::VaultHandle,
    pub(super) current_collection: usize,
    pub(super) current_directory: String,
    pub(super) sidebar_width: f32,
    pub(super) sidebar_resize_start: Option<(gpui::Pixels, f32)>,
    pub(super) request_config_height: Option<f32>,
    pub(super) request_resize_start: Option<(gpui::Pixels, f32)>,
    pub(super) collection_tree: Entity<collection_ui::CollectionTreeSidebar>,
    pub(super) group_edit: Option<GroupEdit>,
    pub(super) group_dialog_open: bool,
    pub(super) group_name: Entity<TextEntry>,
    pub(super) group_error: Option<String>,
    pub(super) request_name: Entity<TextEntry>,
    pub(super) editing_request_name: bool,
    pub(super) request_name_error: Option<String>,
    pub(super) active: usize,
    pub(super) tabs: Vec<usize>,
    /// 标签页右键菜单：(请求下标, 鼠标位置)
    pub(super) tab_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    pub(super) plugins: plugin_ui::State,
    pub(super) curl: Entity<curl_ui::CurlImportDialog>,
    pub(super) trace_started: Option<Instant>,
    pub(super) activity: usize,
    pub(super) show_activity: bool,
    pub(super) variables: Entity<environment_ui::EnvironmentView>,
    pub(super) environment_sidebar: Entity<environment_ui::EnvironmentSidebar>,
    pub(super) proxy: Entity<proxy_ui::ProxyView>,
    pub(super) proxy_sidebar: Entity<proxy_ui::ProxySidebar>,
    pub(super) selected_history: Option<(usize, usize)>,
    pub(super) current_versions: Vec<usize>,
    pub(super) duplicate_version: Option<version_history::DuplicateVersion>,
    pub(super) authentication: Entity<SelectField>,
    pub(super) oauth: Entity<oauth_ui::OAuthView>,
    pub(super) oauth_namespace: String,
    pub(super) oauth_browser_opener: Option<super::oauth_ui::OAuthBrowserOpener>,
    pub(super) endpoint: Entity<SelectField>,
    pub(super) environment: Entity<Select>,
    pub(super) saved_environment: usize,
    pub(super) before_actions: Entity<plugin_ui::BeforeActionsView>,
    pub(super) request_config: Entity<request_config_ui::RequestConfigView>,
    pub(super) response_view: Entity<response_ui::ResponsePanel>,
    pub(super) commands: Entity<CommandPalette>,
    pub(super) response_json: Option<serde_json::Value>,
    /// One plugin header action at a time; dropping the task cancels its worker.
    pub(super) response_header_task: Option<gpui::Task<()>>,
    pub(super) response_data: Option<HttpResponse>,
    pub(super) status: Option<u16>,

    pub(super) mcp_history: Entity<mcp_history_ui::McpHistoryView>,
    pub(super) mcp_history_sidebar: Entity<mcp_history_ui::McpHistorySidebar>,
    pub(super) mcp_server: mcp_ui::ServerState,
    pub(super) background_tasks: background_tasks_ui::State,
    pub(super) ws: Entity<websocket_ui::WebSocketView>,
    pub(super) sending: Option<Task<()>>,
    pub(super) presigned_upload_status: Option<presigned_upload::UploadStatus>,
    pub(super) notice: String,
    pub(super) error: Option<String>,
    pub(super) subscriptions: Vec<Subscription>,
}
impl ApiView {
    pub(super) fn open_curl_import(&mut self, cx: &mut Context<Self>) {
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
        let destination = self
            .workspace
            .collections
            .get(self.current_collection)
            .map(|c| {
                if self.current_directory.is_empty() {
                    c.collection.clone()
                } else {
                    format!("{} / {}", c.collection, self.current_directory)
                }
            })
            .unwrap_or_else(|| "导入的请求（新建集合）".into());
        self.curl
            .update(cx, |dialog, cx| dialog.open(destination, cx));
        cx.notify();
    }
    fn apply_imported_curl(&mut self, draft: Draft, cx: &mut Context<Self>) {
        if self.workspace.collections.is_empty() {
            self.workspace
                .collections
                .push(RequestGroups::create_collection("导入的请求", &[]).unwrap());
            self.current_collection = 0;
            self.current_directory.clear();
        }
        self.add_request(cx);
        let name = reqwest::Url::parse(&draft.url)
            .ok()
            .map(|url| format!("{} {}", draft.method, url.path()))
            .unwrap_or_else(|| format!("{} 导入请求", draft.method));
        let request = &mut self.workspace.entries[self.active].request;
        request.name = name;
        request.draft = draft.clone();
        request.versions[0].draft = draft.clone();
        request.versions[0].detail = "从 cURL 导入".into();
        // Imported fields replace directory defaults; no implicit inherited auth/actions.
        self.load(&draft, cx);
        let tab = if matches!(draft.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
            3
        } else {
            0
        };
        self.request_config
            .update(cx, |cfg, cx| cfg.set_config(tab, cx));
        self.sync_groups(cx);
        self.sync_commands(cx);
        self.workspace.storage_dirty = true;
        self.persist(cx);
        self.notice = "已从 cURL 导入请求".into();
        cx.notify();
    }
    pub(super) fn copy_response_curl(&mut self, cx: &mut Context<Self>) {
        if let Some(command) = self
            .workspace
            .record(self.active)
            .and_then(|record| record.sent_curl.clone())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(curl::filter_response_resolves(
                &command,
            )));
            self.toasts.update(cx, |host, cx| {
                host.push(Toast::new("已复制 cURL 命令").kind(ToastKind::Success), cx)
            });
        }
    }
    pub(super) fn open_mcp_history(&mut self, cx: &mut Context<Self>) {
        self.page = crate::Page::Mcp;
        self.collection_tree
            .update(cx, |tree, cx| tree.clear_menus(cx));
        self.directory_settings = None;
        self.mcp_history
            .update(cx, |view, cx| view.open_with(&self.workspace.storage, cx));
        cx.notify();
    }
    pub(super) fn reload_mcp_history(&mut self, cx: &mut Context<Self>) {
        self.mcp_history
            .update(cx, |view, cx| view.reload_history_with(&self.workspace.storage, cx));
    }
    pub(super) fn reload_tool_sources(&mut self, cx: &mut Context<Self>) {
        self.mcp_history
            .update(cx, |view, cx| view.reload_sources_with(&self.workspace.storage, cx));
    }
    pub(super) fn entry(
        value: &str,
        placeholder: &str,
        cx: &mut Context<Self>,
    ) -> Entity<TextEntry> {
        cx.new(|cx| TextEntry::new(cx, placeholder.to_owned(), value.to_owned()).font_size(12.))
    }

    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let path = storage::Store::default_path().expect("无法确定 SQLite 数据目录");
        let storage = storage::Store::open(&path).expect("无法打开 SQLite 数据库");
        let mut this = Self::with_store(storage, cx);
        this.start_mcp(cx);
        let report = updater::take_report();
        if let Some(report) = report {
            this.update
                .update(cx, |panel, cx| panel.apply_startup_report(report, cx));
        } else if cfg!(target_os = "windows") && !cfg!(debug_assertions) {
            this.check_for_updates(false, cx);
        }
        this
    }

    pub(super) fn with_store(mut storage: storage::Store, cx: &mut Context<Self>) -> Self {
        let data = storage
            .load()
            .expect("无法加载 SQLite 工作区，已保留原文件");
        Self::with_workspace(storage, data, cx)
    }

    pub(super) fn with_workspace(
        storage: storage::Store,
        data: storage::Workspace,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_workspace_vault(storage, data, None, cx)
    }

    pub(super) fn with_workspace_vault(
        storage: storage::Store,
        data: storage::Workspace,
        vault: Option<glint_platform::vault::VaultHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let workspace_list = storage.workspaces().expect("无法读取工作区列表");
        let plugin_host = Self::create_local_plugin_host(&storage, cx);
        Self::with_workspace_vault_preloaded(
            storage,
            data,
            workspace_list,
            plugin_host,
            vault,
            cx,
        )
    }

    pub(super) fn create_local_plugin_host(
        storage: &storage::Store,
        cx: &mut Context<Self>,
    ) -> Entity<glint_plugin_host::PluginHost> {
        let store = match storage.connection.path() {
            Some(path) if !path.is_empty() => {
                let p = std::path::Path::new(path);
                let plugin_db = p.with_file_name("plugins.sqlite3");
                glint_plugin_host::PluginStateStore::open_with_legacy_migration(
                    &plugin_db,
                    Some(p),
                )
                .expect("无法打开插件状态数据库")
            }
            _ => glint_plugin_host::PluginStateStore::memory().expect("无法初始化内存插件状态"),
        };
        let host = glint_plugin_host::PluginHost::with_store(
            store,
            plugins::bundled_plugins(),
            std::sync::Arc::new(plugins::validate_manifest),
        )
        .expect("无法初始化插件宿主");
        cx.new(|_| host)
    }

    pub(super) fn with_workspace_vault_preloaded(
        storage: storage::Store,
        mut data: storage::Workspace,
        workspace_list: Vec<storage::WorkspaceInfo>,
        plugin_host: Entity<glint_plugin_host::PluginHost>,
        vault: Option<glint_platform::vault::VaultHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        let migrated_proxies = data.migrate_proxies();
        let update = cx.new(|cx| update_ui::UpdatePanel::new(data.update_source.as_ref(), cx));
        let selected_environment = data.selected_environment;
        let group_name = Self::entry("", "名称", cx);
        let request_name = Self::entry("", "请求名称", cx);
        let initial = data
            .requests
            .first()
            .map(|r| r.draft.clone())
            .unwrap_or_default();
        let oauth_namespace = storage
            .connection
            .path()
            .and_then(|path| std::fs::canonicalize(path).ok())
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let oauth_namespace = if storage.workspace_id == "default" {
            oauth_namespace
        } else {
            format!("{oauth_namespace}:{}", storage.workspace_id)
        };
        let oauth = cx.new(oauth_ui::OAuthView::new);
        let authentication = cx.new(|cx| {
            SelectField::new(
                [
                    SelectOption::new("bearer", "Bearer"),
                    SelectOption::new("none", "No Auth"),
                    SelectOption::new("oauth2", "OAuth 2.0"),
                ],
                "Token 或 {{api_token}}",
                cx,
            )
            .select_width(112., cx)
        });
        let collection_tree = cx.new(collection_ui::CollectionTreeSidebar::new);
        let endpoint = cx.new(|cx| {
            SelectField::new(
                [
                    "GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS", "WS",
                ]
                .map(|s| SelectOption::new(s, s).color(method_color(s))),
                "https://",
                cx,
            )
        });
        let environment = cx.new(|cx| {
            Select::new(
                data.environments
                    .iter()
                    .enumerate()
                    .map(|(i, label)| SelectOption::new(i.to_string(), label.clone())),
                cx,
            )
            .selected(selected_environment.to_string())
            .width(150.)
        });
        let response_view = cx.new(response_ui::ResponsePanel::new);
        let commands = cx.new(|cx| {
            CommandPalette::with_placeholder(
                Self::command_items(&data.requests),
                "搜索命令或请求…",
                cx,
            )
        });
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&response_view, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &response_view,
            |this: &mut Self, _, event: &response_ui::ResponsePanelEvent, cx| {
                this.handle_response_panel_event(event, cx);
            },
        ));
        subscriptions.push(cx.observe(&collection_tree, |this, _, cx| {
            this.sync_groups(cx);
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(
            &collection_tree,
            |this: &mut Self, _, event: &collection_ui::CollectionTreeEvent, cx| {
                this.handle_collection_tree_event(event, cx);
            },
        ));
        for entry in [&group_name, &request_name] {
            subscriptions.push(cx.observe(entry, |_, _, cx| cx.notify()));
        }
        subscriptions.push(cx.observe(&commands, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&endpoint, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&oauth, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &oauth,
            |this: &mut Self, _, event: &oauth_ui::OAuthEvent, cx| {
                this.handle_oauth_event(event, cx);
            },
        ));
        subscriptions.push(cx.observe(&authentication, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &authentication,
            |this: &mut Self, field, event: &SelectFieldEvent, cx| {
                this.oauth.update(cx, |view, _| view.reset_session());
                let SelectFieldEvent::Changed(value) = event;
                let disabled = value.selected.as_deref() != Some("bearer");
                field.update(cx, |field, cx| field.set_input_disabled(disabled, cx));
                this.sync_inherited_auth(cx);
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe(
            &environment,
            |this: &mut Self, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                this.oauth
                    .update(cx, |view, cx| view.on_environment_changed(cx));
                this.environment.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                this.notice = format!(
                    "已切换到{}",
                    this.environment_name(value.parse::<usize>().unwrap_or(0))
                );
                this.sync_reference_inputs(cx);
                this.ws_invalidate_titles(cx);
                this.ws_select_sync(cx);
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe(
            &commands,
            |this: &mut Self, _, event: &CommandPaletteEvent, cx| {
                if let CommandPaletteEvent::Executed(id) = event {
                    match id.as_ref() {
                        "import-curl" => this.open_curl_import(cx),
                        "import-workspace" => {
                            this.prepare_workspace_transfer(workspace_transfer_ui::Mode::Import, cx)
                        }
                        "export-workspace" => {
                            this.prepare_workspace_transfer(workspace_transfer_ui::Mode::Export, cx)
                        }
                        "mcp-config" => match mcp::configuration() {
                            Ok(config) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    serde_json::to_string_pretty(&config).unwrap(),
                                ));
                                this.notice = "已复制 MCP 配置，可粘贴到 agent 客户端".into();
                                cx.notify();
                            }
                            Err(error) => {
                                this.notice = error;
                                cx.notify();
                            }
                        },
                        "send" => this.send(cx),
                        "save" => this.save(cx),
                        "theme" => this.toggle_theme(cx),
                        id => {
                            if let Ok(index) = id.parse::<usize>() {
                                this.choose(index, cx);
                            }
                        }
                    }
                }
            },
        ));
        let tabs = if data.requests.is_empty() {
            vec![]
        } else {
            vec![0]
        };
        let current_versions = data
            .requests
            .iter()
            .map(|request| {
                let fingerprint = request_fingerprint::Fingerprint::new(&request.draft);
                request
                    .versions
                    .iter()
                    .position(|r| request_fingerprint::Fingerprint::new(&r.draft) == fingerprint)
                    .unwrap_or(0)
            })
            .collect();
        let workspace =
            crate::workspace_service::ApiWorkspace::from_stored(storage, data, None, true);
        let available_plugins = plugin_host.read(cx).enabled_catalog();
        let ws = cx.new(|cx| websocket_ui::WebSocketView::new(&available_plugins, cx));
        subscriptions.push(cx.subscribe(
            &ws,
            |this: &mut ApiView, _, event: &websocket_ui::WebSocketEvent, cx| {
                this.handle_ws_event(event, cx);
            },
        ));
        let before_actions = cx.new(plugin_ui::BeforeActionsView::new);
        subscriptions.push(cx.observe(&before_actions, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &before_actions,
            |this: &mut Self, _, event: &plugin_ui::BeforeActionsEvent, cx| {
                this.handle_before_actions_event(event, cx);
            },
        ));
        let request_config = cx.new(|cx| {
            request_config_ui::RequestConfigView::new(
                initial.body.clone(),
                oauth.clone(),
                ws.clone(),
                before_actions.clone(),
                cx,
            )
        });
        subscriptions.push(cx.observe(&request_config, |_, _, cx| cx.notify()));
        subscriptions.push(cx.subscribe(
            &request_config,
            |this: &mut Self, _, event: &request_config_ui::RequestConfigEvent, cx| {
                this.handle_request_config_event(event, cx);
            },
        ));
        subscriptions.push(cx.observe(&plugin_host, |this, _, cx| {
            this.ws_refresh_decoder_select(cx);
            this.ws_invalidate_titles(cx);
            this.ws_select_sync(cx);
            cx.notify();
        }));
        let api_weak = cx.entity().downgrade();
        let close_api = api_weak.clone();
        let on_close = std::rc::Rc::new(move |_: &mut Window, cx: &mut App| {
            let _ = close_api.update(cx, |this, cx| {
                if this.page == crate::Page::Plugins {
                    this.page = crate::Page::Requests;
                }
                cx.notify();
            });
        });
        let extensions = plugin_ui::build_api_plugin_extensions(&cx.entity(), Some(on_close));
        let plugin_workspace = cx.new(|cx| {
            glint_plugin_host::PluginWorkspace::new(plugin_host.clone(), extensions, cx)
        });
        let plugins = plugin_ui::State::default();
        let proxy = cx.new(|cx| proxy_ui::ProxyView::new(&workspace.storage, cx));
        let proxy_sidebar = cx.new(|cx| proxy_ui::ProxySidebar::new(proxy.clone(), cx));
        let initial_env_snapshot = environment_ui::EnvironmentSnapshot {
            workspace_id: workspace.storage.workspace_id.clone(),
            selected_environment,
            environments: workspace.environments.clone(),
            collections: workspace.collections.clone(),
            proxies: workspace.proxies.clone(),
        };
        let variables = cx.new(|cx| environment_ui::EnvironmentView::new(initial_env_snapshot, cx));
        let environment_sidebar =
            cx.new(|cx| environment_ui::EnvironmentSidebar::new(variables.clone(), cx));
        let host_owns_vault = vault.is_some();
        let vault = vault.unwrap_or_else(|| {
            glint_platform::vault::VaultHandle::unavailable(cx)
        });
        {
            let weak_self = cx.weak_entity();
            subscriptions.push(vault.observe(cx, move |cx| {
                let _ = weak_self.update(cx, |this, cx| {
                    if this.page == crate::Page::Vault {
                        cx.notify();
                    }
                });
            }));
        }
        let mcp_history = {
            let wb_store = cx.weak_entity();
            let store: mcp_history_ui::StoreAccess = std::rc::Rc::new(move |cx, f| {
                let _ = wb_store.update(cx, |this, _| f(&mut this.workspace.storage));
            });
            let wb_active = cx.weak_entity();
            let is_active: mcp_history_ui::ActiveCheck = std::rc::Rc::new(move |cx| {
                wb_active
                    .read_with(cx, |this, _| this.page == crate::Page::Mcp)
                    .unwrap_or(false)
            });
            cx.new(|cx| mcp_history_ui::McpHistoryView::new(store, is_active, cx))
        };
        let mcp_history_sidebar =
            cx.new(|cx| mcp_history_ui::McpHistorySidebar::new(mcp_history.clone(), cx));
        let current_workspace_id = workspace.storage.workspace_id.clone();
        let workspaces = cx.new(|cx| {
            workspace_ui::WorkspaceDialog::new(current_workspace_id, workspace_list, cx)
        });
        let workspace_transfer = cx.new(workspace_transfer_ui::WorkspaceTransferDialog::new);
        let mut this = Self {
            workspace,
            request_editors: Default::default(),
            request_binding: None,
            toasts: cx.new(|_| ToastHost::new()),
            host_policy: HostPolicy {
                workspace_guard: None,
                owns_vault: host_owns_vault,
            },
            host_shell: None,
            plugin_host,
            plugin_workspace,
            page: crate::Page::Requests,
            update,
            workspaces,
            workspace_transfer,
            workspace_transfer_task: None,
            pending_focus_root: false,
            autosave_task: None,
            focus: cx.focus_handle(),
            preferred_light_theme: ThemePreset::DEFAULT_LIGHT,
            preferred_dark_theme: ThemePreset::DEFAULT_DARK,

            vault,
            current_collection: 0,
            directory_settings: None,
            directory_subscription: None,
            activity_panel: cx.new(activity_ui::ActivityPanel::new),
            current_directory: String::new(),
            sidebar_width: 220.,
            sidebar_resize_start: None,
            request_config_height: None,
            request_resize_start: None,
            collection_tree,
            group_name,
            group_edit: None,
            group_dialog_open: false,
            group_error: None,
            request_name,
            editing_request_name: false,
            request_name_error: None,
            active: 0,
            tabs,
            tab_menu: None,
            plugins,
            curl: cx.new(curl_ui::CurlImportDialog::new),
            trace_started: None,
            activity: 0,
            show_activity: false,
            variables,
            environment_sidebar,
            proxy,
            proxy_sidebar,
            selected_history: None,
            current_versions,
            duplicate_version: None,
            authentication,
            oauth,
            oauth_namespace,
            oauth_browser_opener: None,
            endpoint,
            environment,
            saved_environment: selected_environment,
            before_actions,
            request_config,
            response_view,
            commands,
            response_json: None,
            response_header_task: None,
            response_data: None,
            status: None,

            mcp_history,
            mcp_history_sidebar,
            mcp_server: mcp_ui::ServerState::default(),
            background_tasks: Default::default(),
            ws,
            sending: None,
            presigned_upload_status: None,
            notice: "HTTP / WebSocket · 请求与版本自动保存到 SQLite".into(),
            error: None,
            subscriptions,
        };
        let curl_entity = this.curl.clone();
        this.subscriptions.push(cx.subscribe(
            &curl_entity,
            |this, _, event: &curl_ui::CurlImportEvent, cx| match event {
                curl_ui::CurlImportEvent::Imported(draft) => {
                    this.apply_imported_curl(draft.clone(), cx);
                }
                curl_ui::CurlImportEvent::Closed => {
                    cx.notify();
                }
            },
        ));
        let mcp_history_entity = this.mcp_history.clone();
        this.subscriptions
            .push(cx.observe(&mcp_history_entity, |this, _, cx| {
                if this.page == crate::Page::Mcp {
                    cx.notify();
                }
            }));
        this.subscriptions.push(cx.subscribe(
            &mcp_history_entity,
            |this, _, event: &mcp_history_ui::McpHistoryEvent, cx| match event {
                mcp_history_ui::McpHistoryEvent::Notice(msg) => {
                    this.notice = msg.clone();
                    cx.notify();
                }
                mcp_history_ui::McpHistoryEvent::DialogClosed => {
                    cx.notify();
                }
            },
        ));
        let proxy_entity = this.proxy.clone();
        this.subscriptions
            .push(cx.observe(&proxy_entity, |this, _, cx| {
                if this.page == crate::Page::Proxies {
                    cx.notify();
                }
            }));
        this.subscriptions.push(cx.subscribe(
            &proxy_entity,
            |this, _, event: &proxy_ui::ProxyEvent, cx| match event {
                proxy_ui::ProxyEvent::ProfilesChanged { profiles, notice } => {
                    this.workspace.proxies = profiles.clone();
                    this.sync_proxy_binding_options(cx);
                    this.workspace.storage_dirty = true;
                    this.persist(cx);
                    if let Some(msg) = notice {
                        this.notice = msg.clone();
                    }
                    cx.notify();
                }
                proxy_ui::ProxyEvent::ProfileDeleted { id, profiles } => {
                    this.workspace.proxies = profiles.clone();
                    for env in &mut this.workspace.environments {
                        if env.variables.proxy_id.as_ref() == Some(id) {
                            env.variables.proxy_id = None;
                        }
                    }
                    this.variables
                        .update(cx, |view, cx| view.clear_proxy_binding(id, cx));
                    this.sync_proxy_binding_options(cx);
                    this.sync_proxy_bound_environments(cx);
                    this.workspace.storage_dirty = true;
                    this.persist(cx);
                    cx.notify();
                }
                proxy_ui::ProxyEvent::Notice(msg) => {
                    this.notice = msg.clone();
                    cx.notify();
                }
                proxy_ui::ProxyEvent::Toast { message, kind } => {
                    this.toasts.update(cx, |host, cx| {
                        host.push(Toast::new(message.clone()).kind(*kind), cx)
                    });
                }
            },
        ));
        let variables_entity = this.variables.clone();
        this.subscriptions
            .push(cx.observe(&variables_entity, |this, _, cx| {
                if this.page == crate::Page::Environments {
                    cx.notify();
                }
            }));
        this.subscriptions.push(cx.subscribe(
            &variables_entity,
            |this, _, event: &environment_ui::EnvironmentEvent, cx| match event {
                environment_ui::EnvironmentEvent::SaveCurrent => {
                    this.save_environment_variables(cx);
                }
                environment_ui::EnvironmentEvent::SelectGlobalEnvironment(index) => {
                    this.environment.update(cx, |select, cx| {
                        select.set_selected(Some(index.to_string().into()), cx)
                    });
                    this.sync_reference_inputs(cx);
                    cx.notify();
                }
                environment_ui::EnvironmentEvent::RequestCreateEnvironment => {
                    this.group_name
                        .update(cx, |entry, cx| entry.set_value("", cx));
                    this.group_edit = Some(GroupEdit::CreateEnvironment);
                    this.group_error = None;
                    cx.notify();
                }
                environment_ui::EnvironmentEvent::BackToRequests => {
                    if this.page == crate::Page::Environments {
                        this.page = crate::Page::Requests;
                        cx.notify();
                    }
                }
                environment_ui::EnvironmentEvent::UpdateCollectionFile {
                    workspace_id,
                    collection_id,
                    name,
                    previous,
                    next,
                } => {
                    this.update_collection_file_from_view(
                        workspace_id,
                        collection_id,
                        name,
                        previous.as_ref(),
                        next.clone(),
                        cx,
                    );
                }
                environment_ui::EnvironmentEvent::Notice(msg) => {
                    this.notice = msg.clone();
                    cx.notify();
                }
            },
        ));
        let workspaces_entity = this.workspaces.clone();
        this.subscriptions
            .push(cx.observe(&workspaces_entity, |_, _, cx| cx.notify()));
        this.subscriptions.push(cx.subscribe(
            &workspaces_entity,
            |this, _, event: &workspace_ui::WorkspaceDialogEvent, cx| match event {
                workspace_ui::WorkspaceDialogEvent::Switch(id) => {
                    let err = this.switch_workspace(id, cx).err();
                    if err.is_some() {
                        this.workspaces
                            .update(cx, |dialog, cx| dialog.set_error(err, cx));
                    }
                    cx.notify();
                }
                workspace_ui::WorkspaceDialogEvent::Submit { name, edit } => {
                    this.submit_workspace(name.clone(), edit.clone(), cx);
                }
                workspace_ui::WorkspaceDialogEvent::ConfirmDelete(id) => {
                    let result = this.confirm_workspace_deletion(id, cx);
                    this.workspaces
                        .update(cx, |dialog, cx| dialog.set_error(result.err(), cx));
                    cx.notify();
                }
                workspace_ui::WorkspaceDialogEvent::OpenTransfer(mode) => {
                    this.prepare_workspace_transfer(*mode, cx);
                }
                workspace_ui::WorkspaceDialogEvent::Close => {
                    this.pending_focus_root = true;
                    cx.notify();
                }
            },
        ));
        let transfer_entity = this.workspace_transfer.clone();
        this.subscriptions
            .push(cx.observe(&transfer_entity, |_, _, cx| cx.notify()));
        this.subscriptions.push(cx.subscribe(
            &transfer_entity,
            |this, _, event: &workspace_transfer_ui::WorkspaceTransferEvent, cx| match event {
                workspace_transfer_ui::WorkspaceTransferEvent::ChooseArchive => {
                    this.choose_workspace_archive(cx);
                }
                workspace_transfer_ui::WorkspaceTransferEvent::Export { selected } => {
                    this.export_workspace_archive(selected.clone(), cx);
                }
                workspace_transfer_ui::WorkspaceTransferEvent::Import {
                    archive,
                    selected,
                    name,
                } => {
                    this.import_workspace_archive(
                        archive.clone(),
                        selected.clone(),
                        name.clone(),
                        cx,
                    );
                }
                workspace_transfer_ui::WorkspaceTransferEvent::Close => {
                    this.pending_focus_root = true;
                    cx.notify();
                }
            },
        ));
        let update_entity = this.update.clone();
        this.subscribe_update_panel(&update_entity, cx);
        let activity_entity = this.activity_panel.clone();
        this.subscriptions.push(cx.subscribe(
            &activity_entity,
            |this, _, event: &activity_ui::ActivityPanelEvent, cx| match event {
                activity_ui::ActivityPanelEvent::SwitchTab(tab) => {
                    this.page = if *tab == 1 {
                        crate::Page::History
                    } else {
                        crate::Page::Requests
                    };
                    this.activity = *tab;
                    cx.notify();
                }
                activity_ui::ActivityPanelEvent::Close => {
                    this.page = crate::Page::Requests;
                    this.show_activity = false;
                    cx.notify();
                }
                activity_ui::ActivityPanelEvent::RestoreVersion(index) => {
                    this.restore_version(*index, cx);
                }
                activity_ui::ActivityPanelEvent::OpenVersionDiff { index, display_id } => {
                    this.open_version_diff_on_display(*index, *display_id, cx);
                }
                activity_ui::ActivityPanelEvent::SaveVersionTag {
                    request,
                    label,
                    tag,
                } => {
                    this.save_version_tag_value(*request, label, tag.clone(), cx);
                }
                activity_ui::ActivityPanelEvent::SelectHistory { request, index } => {
                    this.select_history_record(*request, *index, cx);
                }
                activity_ui::ActivityPanelEvent::DeleteHistory { request, index } => {
                    this.delete_history_record(*request, *index, cx);
                }
                activity_ui::ActivityPanelEvent::FocusRoot => {
                    this.pending_focus_root = true;
                    cx.notify();
                }
            },
        ));
        this.reload_tool_sources(cx);
        this.reset_proxy_profiles(cx);
        this.workspace.storage_dirty |= migrated_proxies;
        this.reset_variable_rows(cx);
        let env_options = this.environment_select_options();
        this.environment.update(cx, |select, cx| {
            select.set_options(env_options, cx);
            select.set_selected(Some(selected_environment.to_string().into()), cx);
        });
        this.load(&initial, cx);
        this.restore_response(cx);
        let subscription = cx.observe_self(|this, cx| {
            this.background_tasks(cx);
            // Keep the local draft current for rendering; defer workspace-wide work.
            this.capture_draft(cx);
            this.schedule_persist(cx);
        });
        this.subscriptions.push(subscription);
        this.subscriptions.push(cx.on_app_quit(|this, cx| {
            this.persist(cx);
            std::future::ready(())
        }));
        this.sync_theme_state(cx);
        this.subscriptions
            .push(cx.observe_global::<gpui_glint::theme::ActiveTheme>(|this, cx| {
                this.sync_theme_state(cx);
            }));
        this.subscriptions.push(cx.observe_self(|this, cx| {
            if !this.host_policy.owns_vault {
                this.vault.set_visible(this.page == crate::Page::Vault, cx);
            }
        }));
        {
            let weak_self = cx.weak_entity();
            if let Some(sub) = this.vault.subscribe_navigation(cx, move |cx| {
                let _ = weak_self.update(cx, |this, cx| {
                    if !this.host_policy.owns_vault {
                        this.page = crate::Page::Vault;
                        cx.notify();
                    }
                });
            }) {
                this.subscriptions.push(sub);
            }
        }
        this
    }

    pub(super) fn proxy_bound_environments(&self) -> HashMap<String, Vec<String>> {
        let mut bound: HashMap<String, Vec<String>> = HashMap::new();
        for env in &self.workspace.environments {
            if let Some(proxy_id) = &env.variables.proxy_id {
                bound
                    .entry(proxy_id.clone())
                    .or_default()
                    .push(env.name.clone());
            }
        }
        bound
    }

    pub(super) fn sync_proxy_bound_environments(&mut self, cx: &mut Context<Self>) {
        let bound = self.proxy_bound_environments();
        self.proxy
            .update(cx, |view, cx| view.set_bound_environments(bound, cx));
    }

    pub(super) fn reset_proxy_profiles(&mut self, cx: &mut Context<Self>) {
        let profiles = self.workspace.proxies.clone();
        let bound = self.proxy_bound_environments();
        self.proxy
            .update(cx, |view, cx| view.reset_profiles(profiles, bound, cx));
        self.sync_proxy_binding_options(cx);
    }

    pub(super) fn proxy_drafts(&self, cx: &App) -> Result<Vec<environment::ProxyProfile>, String> {
        self.proxy.read(cx).proxy_drafts(cx)
    }

    pub(super) fn has_unsaved_proxies(&self, cx: &App) -> bool {
        self.proxy.read(cx).has_unsaved_proxies(cx)
    }

    pub(super) fn subscribe_update_panel(
        &mut self,
        panel: &Entity<update_ui::UpdatePanel>,
        cx: &mut Context<Self>,
    ) {
        self.subscriptions
            .push(cx.observe(panel, |_, _, cx| cx.notify()));
        self.subscriptions.push(cx.subscribe(
            panel,
            |this, _, event: &update_ui::UpdateEvent, cx| match event {
                update_ui::UpdateEvent::SourceChanged(source) => {
                    let previous = this.workspace.update_source.clone();
                    this.workspace.update_source = source.clone();
                    this.workspace.storage_dirty = true;
                    this.persist(cx);
                    if let Some(error) = this.workspace.storage_error.clone() {
                        this.workspace.update_source = previous.clone();
                        this.workspace.storage_dirty = true;
                        this.update.update(cx, |panel, cx| {
                            panel.revert_source(previous, format!("保存更新源失败：{error}"), cx)
                        });
                    }
                    cx.notify();
                }
                update_ui::UpdateEvent::SequenceUpdated(sequence) => {
                    if let Some(source) = &mut this.workspace.update_source {
                        source.minimum_sequence = *sequence;
                        this.workspace.storage_dirty = true;
                        this.persist(cx);
                    }
                }
                update_ui::UpdateEvent::RequestDownload(update) => {
                    this.download_update(update.clone(), cx);
                }
                update_ui::UpdateEvent::RequestInstall => {
                    this.install_update(cx);
                }
            },
        ));
    }

    pub(super) fn attach_update_panel(
        &mut self,
        panel: Entity<update_ui::UpdatePanel>,
        cx: &mut Context<Self>,
    ) {
        self.update = panel.clone();
        self.subscribe_update_panel(&panel, cx);
    }

    pub(super) fn update_can_restart(&mut self, cx: &mut Context<Self>) -> bool {
        self.flush_request_editors(cx);
        let reason = if self.sending.is_some()
            || self.request_editors.values().any(|shared| shared.running)
        {
            Some("请求正在执行，请完成或取消请求后更新")
        } else if self.has_unsaved_environment(cx) {
            Some("环境设置有未保存修改，请保存或放弃修改后更新")
        } else if self.group_edit.is_some() || self.editing_request_name {
            Some("请完成名称编辑后更新")
        } else {
            self.persist(cx);
            self.workspace
                .storage_error
                .as_ref()
                .map(|_| "工作区尚未保存成功，请处理保存错误后更新")
        };
        let ok = reason.is_none();
        self.update
            .update(cx, |panel, cx| panel.set_error(reason.map(str::to_owned), cx));
        ok
    }

    pub(super) fn check_for_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.host_shell.is_some() {
            return;
        }
        self.update
            .update(cx, |panel, cx| panel.check_for_updates(manual, cx));
    }

    pub(super) fn download_update(&mut self, update: updater::Update, cx: &mut Context<Self>) {
        if !updater::can_install() {
            cx.open_url(&update.release_url());
            return;
        }
        if !self.update_can_restart(cx) {
            cx.notify();
            return;
        }
        self.update
            .update(cx, |panel, cx| panel.start_download(update, cx));
    }

    pub(super) fn install_update(&mut self, cx: &mut Context<Self>) {
        if !self.update_can_restart(cx) {
            return;
        }
        self.update
            .update(cx, |panel, cx| panel.launch_ready_installer(cx));
    }

    /// Return summaries of saved requests across collections for host tool windows.
    pub fn collection_request_summaries(&self) -> Vec<ApiRequestSummary> {
        let workspace = self.workspace.storage.workspace_id.clone();
        self.workspace
            .entries
            .values()
            .map(|entry| ApiRequestSummary {
                workspace: workspace.clone(),
                request_id: entry.request.id.clone(),
                name: entry.request.name.clone(),
                collection: entry.request.collection.clone(),
                method: entry.request.draft.method.clone(),
                url: entry.request.draft.url.clone(),
            })
            .collect()
    }

    /// Return summaries of the most recent execution history records across requests.
    pub fn recent_history_summaries(&self, limit: usize) -> Vec<ApiHistorySummary> {
        let workspace = self.workspace.storage.workspace_id.clone();
        let mut items = Vec::new();
        for entry in self.workspace.entries.values() {
            for record in entry.request.history.iter().rev() {
                items.push(ApiHistorySummary {
                    workspace: workspace.clone(),
                    request_id: entry.request.id.clone(),
                    name: entry.request.name.clone(),
                    method: record.draft.method.clone(),
                    url: record.draft.url.clone(),
                    status_label: record.label.clone(),
                    time: record.time.clone(),
                });
                if items.len() >= limit {
                    return items;
                }
            }
        }
        items
    }
}
