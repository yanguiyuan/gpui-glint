//! Shared workbench state, construction, and workspace initialization.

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
pub(super) struct PairInput {
    pub(super) enabled: bool,
    pub(super) key: Entity<TextEntry>,
    pub(super) value: Entity<TextEntry>,
    pub(super) note: Entity<TextEntry>,
    pub(super) expires_in: Entity<TextEntry>,
}
pub struct Workbench {
    pub(super) workspace: crate::workspace_service::ApiWorkspace,
    pub(super) page: crate::Page,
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

    pub(super) vault: Entity<glint_vault::VaultPage>,
    pub(super) host_owns_vault: bool,
    pub(super) current_collection: usize,
    pub(super) show_collection_menu: bool,
    pub(super) current_directory: String,
    pub(super) sidebar_width: f32,
    pub(super) sidebar_resize_start: Option<(gpui::Pixels, f32)>,
    pub(super) request_config_height: Option<f32>,
    pub(super) request_resize_start: Option<(gpui::Pixels, f32)>,
    pub(super) collapsed_directories: HashSet<(usize, String)>,
    pub(super) hovered_tree_row: Option<String>,
    pub(super) tree_drop: Option<(model::TreeNode, model::Placement)>,
    pub(super) tree_menu: Option<(usize, String)>,
    pub(super) tree_context_menu: Option<(gpui::Point<gpui::Pixels>, Option<model::TreeNode>)>,
    pub(super) request_menu: Option<usize>,
    pub(super) tree_delete: Option<model::TreeNode>,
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
    pub(super) config: usize,
    pub(super) plugins: plugin_ui::State,
    pub(super) response_tab: usize,
    pub(super) curl: Entity<curl_ui::CurlImportDialog>,
    pub(super) request_preview: Entity<CodeCard>,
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
    pub(super) filter: Entity<TextEntry>,
    pub(super) authentication: Entity<SelectField>,
    pub(super) oauth: oauth_ui::Inputs,
    pub(super) oauth_namespace: String,
    pub(super) oauth_browser_opener: Option<super::oauth_ui::OAuthBrowserOpener>,
    pub(super) skip_tls_verification: bool,
    pub(super) endpoint: Entity<SelectField>,
    pub(super) environment: Entity<Select>,
    pub(super) saved_environment: usize,
    pub(super) pair_delete: Option<(usize, gpui::EntityId)>,
    pub(super) params: Vec<PairInput>,
    pub(super) headers: Vec<PairInput>,
    pub(super) cookies: Vec<PairInput>,
    pub(super) extractors: Vec<PairInput>,
    pub(super) extractor_cells: Vec<Entity<json_picker_ui::ExtractorCell>>,
    pub(super) extractors_table: Entity<DataTable>,
    pub(super) trigger_rows: Vec<PairInput>,
    pub(super) trigger_requests: Option<Vec<model::Request>>,
    pub(super) triggers_table: Entity<DataTable>,
    pub(super) params_table: Entity<DataTable>,
    pub(super) headers_table: Entity<DataTable>,
    pub(super) response_headers_table: Entity<DataTable>,
    pub(super) response_headers_scroll: gpui::ScrollHandle,
    pub(super) response_header_entries: Vec<[Entity<TextEntry>; 2]>,
    pub(super) cookies_table: Entity<DataTable>,
    pub(super) body: Entity<CodeCard>,
    pub(super) body_format: BodyFormat,
    pub(super) binary_body: Option<model::BinaryBody>,
    pub(super) binary_file_variable: Option<String>,
    pub(super) form: Vec<PairInput>,
    pub(super) form_table: Entity<DataTable>,
    pub(super) response: Entity<CodeCard>,
    pub(super) response_search: Entity<TextEntry>,
    pub(super) show_response_search: bool,
    pub(super) response_search_index: Option<usize>,
    pub(super) response_search_count: usize,
    pub(super) commands: Entity<CommandPalette>,
    pub(super) response_json: Option<serde_json::Value>,
    pub(super) json_nodes: Vec<json_path::JsonNode>,
    pub(super) json_pick: Option<usize>,
    pub(super) json_hover: Option<usize>,
    pub(super) json_menu: Option<(json_path::JsonNode, gpui::Point<gpui::Pixels>)>,
    /// Response header context menu: the header row index and the right-click position.
    pub(super) response_header_menu: Option<(usize, gpui::Point<gpui::Pixels>)>,
    /// One plugin header action at a time; dropping the task cancels its worker.
    pub(super) response_header_task: Option<gpui::Task<()>>,
    pub(super) response_data: Option<HttpResponse>,
    pub(super) status: Option<u16>,
    pub(super) pretty: bool,
    pub(super) html_preview: bool,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(super) html_webview: Option<Entity<gpui_glint::components::WebView>>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(super) html_webview_source: Option<String>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(super) html_window: Option<gpui::WindowId>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub(super) html_windows: HashMap<
        gpui::WindowId,
        (
            Option<Entity<gpui_glint::components::WebView>>,
            Option<String>,
        ),
    >,

    pub(super) mcp_history: Entity<mcp_history_ui::McpHistoryView>,
    pub(super) mcp_history_sidebar: Entity<mcp_history_ui::McpHistorySidebar>,
    pub(super) mcp_server: mcp_ui::ServerState,
    pub(super) background_tasks: background_tasks_ui::State,
    pub(super) ws: websocket_ui::State,
    pub(super) sending: Option<Task<()>>,
    pub(super) presigned_upload_status: Option<presigned_upload::UploadStatus>,
    /// Request-local enable/disable override for `request.presigned-upload` plugins:
    /// `(request_id, plugin_entry_key) -> enabled`. Absent entries follow `request_match`.
    pub(super) presigned_upload_overrides: HashMap<(String, String), bool>,
    pub(super) notice: String,
    pub(super) error: Option<String>,
    pub(super) subscriptions: Vec<Subscription>,
    pub(super) row_subscriptions: Vec<Subscription>,
}
impl Workbench {
    pub(super) fn open_curl_import(&mut self, cx: &mut Context<Self>) {
        self.show_collection_menu = false;
        self.tree_menu = None;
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
        self.config = if matches!(draft.method.as_str(), "POST" | "PUT" | "PATCH" | "DELETE") {
            3
        } else {
            0
        };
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
        self.show_collection_menu = false;
        self.tree_menu = None;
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
        vault: Option<Entity<glint_vault::VaultPage>>,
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
        vault: Option<Entity<glint_vault::VaultPage>>,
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
        let oauth = oauth_ui::Inputs::new(cx);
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
        let filter = Self::entry("", "筛选集合、目录或请求…", cx);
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
        let body = cx.new(|cx| CodeCard::new(cx, "json", initial.body.clone()));
        let response = cx.new(|cx| {
            CodeCard::new(cx, "json", "")
                .read_only(true)
                .show_header(false)
                .viewport()
        });
        let request_preview = cx.new(|cx| {
            CodeCard::new(cx, "http", "")
                .read_only(true)
                .show_header(false)
                .viewport()
        });
        let commands = cx.new(|cx| {
            CommandPalette::with_placeholder(
                Self::command_items(&data.requests),
                "搜索命令或请求…",
                cx,
            )
        });
        let response_search = Self::entry("", "搜索响应体…", cx);
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.observe(&response_search, |this: &mut Self, _, cx| {
            this.sync_response_search(false, cx);
        }));
        subscriptions.push(cx.observe(&filter, |this, _, cx| {
            this.sync_groups(cx);
            cx.notify();
        }));
        for entry in [&group_name, &request_name] {
            subscriptions.push(cx.observe(entry, |_, _, cx| cx.notify()));
        }
        subscriptions.push(cx.observe(&body, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&commands, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&endpoint, |_, _, cx| cx.notify()));
        for field in &oauth.fields {
            subscriptions.push(cx.observe(field, |this: &mut Self, _, cx| {
                this.oauth.cancel();
                this.oauth.ready = None;
                this.oauth.error = None;
                cx.notify();
            }));
        }
        subscriptions.push(cx.observe(&authentication, |_, _, cx| cx.notify()));
        subscriptions.push(cx.observe(&oauth.secret, |this: &mut Self, _, cx| {
            this.oauth_secret_changed(cx);
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(
            &oauth.inheritance,
            |this: &mut Self, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                this.authentication
                    .update(cx, |f, cx| f.set_selected(Some(value.clone()), cx));
                this.sync_inherited_auth(cx);
                this.refresh_auth_profiles(cx);
                this.schedule_persist(cx);
                cx.notify();
            },
        ));
        subscriptions.push(cx.subscribe(
            &authentication,
            |this: &mut Self, field, event: &SelectFieldEvent, cx| {
                this.oauth.cancel();
                this.oauth.ready = None;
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
                this.oauth.cancel();
                this.oauth.ready = None;
                this.oauth.message = "环境已切换，发送时检查该环境的授权".into();
                this.environment.update(cx, |select, cx| {
                    select.set_selected(Some(value.clone()), cx)
                });
                this.notice = format!(
                    "已切换到{}",
                    this.environment_name(value.parse::<usize>().unwrap_or(0))
                );
                this.sync_reference_inputs(cx);
                this.ws_invalidate_titles();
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
        let make_table = |cx: &mut Context<DataTable>| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("", 48.),
                    TableColumn::new("键", 120.).flexible(),
                    TableColumn::new("值", 120.).flexible(),
                    TableColumn::new("说明", 140.),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .add_row("添加空行")
        };
        let params_table = cx.new(|cx| make_table(cx).empty_row("暂无请求参数。"));
        let headers_table = cx.new(|cx| make_table(cx).empty_row("暂无请求头。"));
        let cookies_table = cx.new(|cx| {
            make_table(cx)
                .empty_row("暂无 Cookie 字段覆盖。")
                .add_row("添加 Cookie 字段覆盖")
        });
        let form_table = cx.new(|cx| {
            make_table(cx)
                .empty_row("暂无表单字段。")
                .add_row("添加表单字段")
        });
        let triggers_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("启用", 48.),
                    TableColumn::new("条件", 130.),
                    TableColumn::new("变量名", 140.).flexible(),
                    TableColumn::new("动作", 110.),
                    TableColumn::new("目标请求（同集合）", 220.).flexible(),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无规则触发器。")
            .add_row("添加规则触发器")
        });
        let extractors_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("", 48.),
                    TableColumn::new("环境变量名", 160.).flexible(),
                    TableColumn::new("JSONPath", 240.).flexible(),
                    TableColumn::new("有效期 JSONPath（秒）", 180.),
                    TableColumn::new("", 36.),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无提取规则。")
            .add_row("添加提取规则")
        });
        let response_headers_table = cx.new(|cx| {
            DataTable::new(
                cx,
                [
                    TableColumn::new("名称", 180.),
                    TableColumn::new("值", 240.).flexible(),
                ],
                [],
            )
            .document()
            .compact()
            .empty_row("暂无响应头。")
        });
        for (kind, table) in [
            (0, &params_table),
            (1, &headers_table),
            (2, &cookies_table),
            (3, &extractors_table),
            (4, &form_table),
            (5, &triggers_table),
        ] {
            subscriptions.push(cx.subscribe(
                table,
                move |this: &mut Self, _, event: &TableEvent, cx| {
                    if let TableEvent::AddRow = event {
                        let row = if kind == 3 {
                            this.extractor_input(&Pair::new("", "", ""), cx)
                        } else {
                            this.pair(&Pair::new("", "", ""), cx)
                        };
                        match kind {
                            1 => this.headers.push(row),
                            2 => this.cookies.push(row),
                            3 => this.extractors.push(row),
                            4 => this.form.push(row),
                            5 => this.trigger_rows.push(row),
                            _ => this.params.push(row),
                        }
                        this.sync_pair_tables(cx);
                        cx.notify();
                    }
                },
            ));
        }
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
        let (ws, ws_subs) = websocket_ui::State::new(&available_plugins, cx);
        subscriptions.extend(ws_subs);
        subscriptions.push(cx.observe(&plugin_host, |this, _, cx| {
            this.ws_refresh_decoder_select(cx);
            this.ws_invalidate_titles();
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
            cx.new(|cx| glint_vault::VaultPage::new(glint_vault::default_path(), cx))
        });
        subscriptions.push(cx.observe(&vault, |this, _, cx| {
            if this.page == crate::Page::Vault {
                cx.notify();
            }
        }));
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

            host_owns_vault,
            vault,
            current_collection: 0,
            show_collection_menu: false,
            directory_settings: None,
            directory_subscription: None,
            activity_panel: cx.new(activity_ui::ActivityPanel::new),
            current_directory: String::new(),
            sidebar_width: 220.,
            sidebar_resize_start: None,
            request_config_height: None,
            request_resize_start: None,
            collapsed_directories: HashSet::new(),
            hovered_tree_row: None,
            tree_drop: None,
            tree_menu: None,
            tree_context_menu: None,
            request_menu: None,
            tree_delete: None,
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
            config: 0,
            plugins,
            response_tab: 0,
            curl: cx.new(curl_ui::CurlImportDialog::new),
            request_preview,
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
            filter,
            authentication,
            oauth,
            oauth_namespace,
            oauth_browser_opener: None,
            skip_tls_verification: false,
            endpoint,
            environment,
            saved_environment: selected_environment,
            pair_delete: None,
            params: vec![],
            headers: vec![],
            cookies: vec![],
            extractors: vec![],
            extractor_cells: vec![],
            extractors_table,
            trigger_rows: vec![],
            trigger_requests: None,
            triggers_table,
            params_table,
            headers_table,
            response_headers_table,
            response_headers_scroll: gpui::ScrollHandle::new(),
            response_header_entries: vec![],
            cookies_table,
            body,
            body_format: BodyFormat::Raw,
            binary_body: None,
            binary_file_variable: None,
            form: vec![],
            form_table,
            response,
            response_search,
            show_response_search: false,
            response_search_index: None,
            response_search_count: 0,
            commands,
            response_json: None,
            json_nodes: vec![],
            json_pick: None,
            json_hover: None,
            json_menu: None,
            response_header_menu: None,
            response_header_task: None,
            response_data: None,
            status: None,
            pretty: true,
            html_preview: false,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_webview: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_webview_source: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_window: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            html_windows: HashMap::new(),

            mcp_history,
            mcp_history_sidebar,
            mcp_server: mcp_ui::ServerState::default(),
            background_tasks: Default::default(),
            ws,
            sending: None,
            presigned_upload_status: None,
            presigned_upload_overrides: HashMap::new(),
            notice: "HTTP / WebSocket · 请求与版本自动保存到 SQLite".into(),
            error: None,
            subscriptions,
            row_subscriptions: vec![],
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
            if !this.host_owns_vault {
                this.vault.update(cx, |vault, cx| {
                    vault.set_visible(this.page == crate::Page::Vault, cx);
                });
            }
        }));
        this.subscriptions.push(cx.subscribe(
            &this.vault,
            |this, _, _: &glint_vault::VaultEvent, cx| {
                if !this.host_owns_vault {
                    this.page = crate::Page::Vault;
                    cx.notify();
                }
            },
        ));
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
}
