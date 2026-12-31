# gpui-glint 全项目架构改造 TodoList

> 本清单跟踪模块内部重构。跨模块平台改造见[架构全景](glint-platform.md)和[实施路线图](glint-platform-roadmap.md)。

- **评估日期**：2026-12-28
- **适用范围**：根 crate `gpui-glint` 与 `crates/` 下全部 16 个 workspace crate
- **关联文档**：衔接 [architecture.md](architecture.md)（四层单向架构与按名识层命名规范）、[architecture-modularization.md](architecture-modularization.md)（全局配置中心与后台服务 RAII 启停）与 [refactoring-roadmap.md](refactoring-roadmap.md)（历史 P0–P3-10 已基本收官），作为当前全仓库的统一重构追踪清单。

---

## 1. 当前进度与全工作区现状快照

### 近期已完成基建
- [x] **`gpui-glint` 全局 `ActiveTheme`**：新增 `src/theme/global.rs`（`ActiveTheme`、`active_theme`、`resolve_theme`、`set_active_theme`、`GlintThemeExt`），统一 `src/desktop.rs` 委托导出，升级全部 52 个有状态 `Entity` 组件及 `RoundedCard`、`PhotoPreview`/`PdfPreview` 为 `Option<ThemePreset>`（默认跟随全局，`.theme(...)` / `.set_theme(...)` 保留为显式局部覆盖，新增 `.clear_theme(cx)`）。
- [x] **`glint-db` 全局 Theme 试点迁移**：移除 `DbWorkspace` 的 `theme` 字段、`host_theme()` 与 65 行手工瀑布式 `set_host_theme`，并清理 `crates/glint-workbench/src/modules.rs` 中的 `db` 主题同步分支与多余监听。
- [x] **P1-1 / P1-2 七个轻中型 crate 全局 Theme 迁移**：完成 `glint-vault`、`glint-plugin-host`、`glint-app`、`glint-web`（保留 `observe_global::<ActiveTheme>` 同步原生 WebView JS `bridge::js_set_theme`）、`glint-req`、`glint-mdeditor`、`glint-ide`（含 `ConflictView`、`CommitDiff`、`GitCommitState` 及各子面板有状态控件去锁定），并在 `glint-agent` / `glint-api` 桥接 `set_active_theme`，清理 `glint-workbench/src/modules.rs` 对应分发。
- [x] **P1-3 / P1-4 全工作区全局 Theme 收官**：完成 `glint-api`、`glint-agent`、`glint-workbench` 全局 `ActiveTheme` 迁移，彻底删除 `sync_theme` / `apply_theme_to_children` 与所有 `set_theme` / `set_host_theme` / `host_theme` 瀑布分发，仅保留 `glint-web` 原生 WebView JS 同步及 `set_host_theme_preferences`（明暗偏好对）。

### 各 Crate 现状快照（2026-12-28 实测）

| Crate | 行数 | 文件数 | 剩余 `set_theme` / `host_theme` | 核心上帝结构体 & `impl` 分散 | 非 `_ui` 含 `gpui` 文件 | 改造优先级 |
| --- | ---: | ---: | --- | --- | ---: | --- |
| `gpui-glint` | 103,078 | 192 | 127（内部/覆盖）/ 0 | 5 个 >1,500 行大文件；2 个返回 `Stateful<Div>` 的 `IntoElement`（`Button` / `IconButton`） | 0 | P4 |
| `glint-agent` | 106,965 | 168 | **0 / 0（已迁移）** | `AgentWorkspace`（85 字段，64 个 `impl` 文件共 41,770 行） | 36 | P2 / P3 |
| `glint-api` | 60,856 | 96 | **0 / 0（已迁移）** | `ApiView`（旧名 `Workbench`，零 `WeakEntity<Workbench>`；已抽出 `ActivityPanel`、`ExtractorCell`、`OAuthView`、`WebSocketView`、`CollectionTreeSidebar`、`ResponsePanel`、`RequestConfigView`、`BeforeActionsView`） | 11 | P2-API-1 已收官 |
| `glint-ide` | 27,214 | 64 | **0 / 0（已迁移）** | `ProjectFiles`（92 字段，17 个 `impl` 文件共 10,465 行） | 23 | P2 / P3 |
| `glint-app` | 11,647 | 21 | **0 / 0（已迁移）** | `Applications`（9 个 `impl` 文件） | 9 | P2 |
| `glint-db` | 7,981 | 21 | **0 / 0（已迁移）** | `DbWorkbench`（薄 L1 协调器，零 `park/restore`，独立 `TableTabView`/`SqlTabView`/`SchemaSidebar`/Dialog 实体） | **0（标杆完成）** | 完成 |
| `glint-workbench` | 6,896 | 15 | **0 / 0（已迁移）** | `Workbench`（硬编码 `api_tools` 前缀路由） | 0 | P4 |
| `glint-mdeditor` | 4,919 | 11 | **0 / 0（已迁移）** | `MarkdownWorkspace`（48 字段，5 个 `impl` 文件） | 6 | P2 |
| `glint-plugin-host` | 4,412 | 10 | **0 / 0（已迁移）** | `ui/manager.rs`（1,102 行） | 1 | P2 / P3 |
| `glint-web` | 3,951 | 9 | **4（仅 WebView JS）/ 0（已迁移）** | `WebWorkspace`（34 字段，6 个 `impl` 文件） | 5 | P2 |
| `glint-req` | 3,789 | 5 | **0 / 0（已迁移）** | `lib.rs`（1,824 行单文件） | 1 | P2 |
| `glint-vault` | 3,412 | 10 | **0 / 0（已迁移）** | `VaultPage`（3 个 `impl` 文件） | 0 | 收口完成 |
| `glint-plugin*` / `glint-runtime` | 3,977 | 21 | 0 / 0 | 纯 L3 基础库，结构健康 | 0 | 保持现状 |

> 注：`glint-plugin*` / `glint-runtime` 包含 `glint-plugin`（977 行）、`glint-plugin-registry`（1,148 行）、`glint-plugin-server`（961 行）、`glint-plugin-cli`（307 行）和 `glint-runtime`（584 行）；`gpui-glint/src` 当前零业务前缀（`Proxy*`/`OAuth*`/`Env*`/`Mcp*`/`Agent*`/`Workbench*`）泄漏。

---

## 2. P0：编译与测试基线止血（优先处理）

- [x] **P0-1 修复 `glint-app` 编译报错（阻断 `cargo check --workspace` 与 `glint-workbench`）**
  - **涉及文件**：`crates/glint-app/src/doctor.rs:327,368`（`let scroll = div()` 缺少 `mut`，导致 `scroll = scroll.child(...)` 报 `E0384`）。
  - **验收**：`cargo check --workspace` 与 `cargo test -p glint-workbench --no-run` 0 error。
- [x] **P0-2 修复 `gpui-glint` 6 个既有失败单元测试**
  - **涉及测试**：
    - `components::selection_expand::tests::grows_word_brackets_line_then_all`（`src/components/selection_expand.rs:75`）
    - `components::code_card::tests::link_tooltip_strips_windows_verbatim_prefix`（`src/components/code_card/tests.rs:1433`，macOS 路径分隔符兼容）
    - `components::code_card::tests::json_folding_clicks_preserve_source_copy_and_reveal_search_hits`（`src/components/code_card/tests.rs:595`）
    - `components::code_card::tests::large_readonly_viewport_shapes_visible_rows_and_scrolls`（`src/components/code_card/tests.rs:794`）
    - `components::code_card::tests::sticky_scope_line_numbers_align_with_folded_gutter`（`src/components/code_card/tests.rs:1579`）
    - `components::file_preview::tests::breadcrumbs_sidebar_navigation_and_popover_entry_click`（`src/components/file_preview/tests.rs:634`）
  - **验收**：`cargo test -p gpui-glint --lib` 全绿通过。

---

## 3. P1：全局 Theme（`ActiveTheme`）全工作区收口

> **迁移要点**：有状态控件显式调用 `.theme(...)` / `.set_theme(...)` 代表“局部锁定”，迁移时必须**成对删除**“构造子控件时的 `.theme(theme)`”与“切换时的 `set_theme(...)`”，否则子控件会被钉死在初始主题。

- [x] `gpui-glint` 全局 `ActiveTheme` 核心 API 与有状态组件升级
- [x] `glint-db` 全局 Theme 试点迁移（0 处残留 `set_theme` / `host_theme`）
- [x] **P1-1 轻量 crate 批量迁移**
  - `glint-vault`（0 处 `set_theme`）
  - `glint-plugin-host`（0 处 `set_theme`）
  - `glint-app`（0 处 `set_theme`）
- [x] **P1-2 中型工作台迁移**
  - `glint-web`（仅保留原生 WebView JS 同步 `bridge::js_set_theme`，移除 GPUI `host_theme`/`set_host_theme`；`glint-workbench` 中的 `web_history_sidebars` 留待 P1-3）
  - `glint-req`（0 处 `set_theme` / `host_theme`）
  - `glint-mdeditor`（0 处 `set_theme` / `host_theme`）
  - `glint-ide`（0 处 `set_theme` / `host_theme`）
- [x] **P1-3 大型工作台迁移**
  - `glint-api`（0 处 `set_theme` / `host_theme`，保留 `set_host_theme_preferences`）
  - `glint-agent`（0 处 `set_theme` / `host_theme`，保留 `toggle_host_theme` / `set_host_dark_mode` / `host_light_theme` / `host_dark_theme`）
- [x] **P1-4 `glint-workbench` 收口**
  - 已删除 `crates/glint-workbench/src/modules.rs` 中的 `sync_theme` 及全部手动分发，清理 `switcher`/`popouts`/`shell`/`navigation`/`background_tasks`/`desktop_adapter`/`web_history_sidebars` 的主题存储与 `set_theme`，统一收敛为单一 `gpui_glint::theme::set_active_theme(cx, theme)`。
- [x] **P1-5 L4 无状态组件升级评估**
  - 已将 12 个文件（13 个无状态组件）升级为 `#[derive(IntoElement)]` + `impl RenderOnce` + `Option<ThemePreset>`（经由 `crate::theme::resolve_theme(self.theme, cx)` 自动跟随全局 `ActiveTheme`，保留 `.theme(...)` 作为局部覆盖）：`avatar.rs`（`Avatar`、`AvatarGroup`）、`closable_tabs.rs`、`collapsible.rs`、`inline_confirm.rs`、`layout.rs`（`AppLayout`）、`notice_toast.rs`、`operation_panel.rs`、`progress_bar.rs`、`shimmer_text.rs`、`side_tabs.rs`、`skeleton.rs`、`tabs.rs`；同步迁移全部 `.render()` 调用并新增全局主题与局部覆盖单测 `skeleton::tests::resolves_global_active_theme_and_preserves_explicit_override`。
  - **刻意保留 `IntoElement` + `.render(self) -> Stateful<Div>`（2 个文件）**：`button.rs`（`Button`，416 处调用）与 `icon.rs`（`IconButton`，189 处调用）。二者需向调用方返回裸 `Stateful<Div>` 以链式挂载 `.on_click(...)` / `.debug_selector(...)` / `.id(...)` / `.flex_shrink_0()` 等方法；由于固有 `.render(self)` 没有 `&App` 上下文，改为 `Option<ThemePreset>` 会导致省略 `.theme(...)` 时静默回退到浅色 `Moonstone`，故维持显式 `theme: ThemePreset`。

---

## 4. P2：拆解核心上帝结构体（L1 薄协调层 + L2 独立 `Entity + EventEmitter`）

### 4.1 `crates/glint-db`（全仓库四层改造标杆试点 — 已完成）

- [x] **P2-DB-1 纯化 L3**：抽出 `dsn.rs`（从 `connection_dialog.rs` 剥离 `parse_dsn`）、`link_graph.rs`（从 `links.rs` 剥离双向关联图）、`table_format.rs`（CSV 导出、自适应列宽、行/列 JSON 与单元格详情格式化）；拆分 `driver.rs` 为 `driver/{mod,sqlite,mysql,postgres,cell_edit}.rs` 并引入 `trait DbDriver`；`agent_tools.rs` 保持纯 L3（零 `use gpui`）。
- [x] **P2-DB-2 弹窗实体化**：抽出 `ConnectionDialog`（`connection_dialog_ui.rs`）、`CellEditorDialog` 与 `CellDetailDialog`（`cell_editor_ui.rs`）为独立 `Entity + EventEmitter`，消除 `render.rs` 中 5 处 `WeakEntity` 回调闭包以及宿主的 `_test_task` / `_save_task`。
- [x] **P2-DB-3 Tab 实体化**：抽出 `TableTabView`（`table_tab_ui/{mod,views}.rs`）与 `SqlTabView`（`sql_tab_ui.rs`），彻底删除 `park_active_tab` / `restore_tab` / `OpenTableState` / `OpenSqlState`，实现多 SQL Tab 并发查询（含新增单测 `multiple_sql_tabs_maintain_independent_state_and_results`）。
- [x] **P2-DB-4 侧边栏与宿主瘦身**：抽出 `SchemaSidebar`（`sidebar_ui.rs`），将 `DbWorkspace` 收敛为薄协调器 `DbWorkbench`（`workbench.rs` + `shell_ui.rs`，保留 `pub use workbench::DbWorkbench as DbWorkspace;` 兼容 `glint-workbench`）。

### 4.2 `crates/glint-api`（P2-API-1 与 P2-API-2 均已完成）

- [x] **P2-API-1 独立大页迁移为 `Entity + EventEmitter`**（参照标杆：`proxy_ui/`、`environment_ui/`、`mcp_history_ui/`、`curl_ui.rs`、`activity_ui.rs`、`oauth_ui/`、`websocket_ui/`、`collection_ui/`、`response_ui/`、`request_config_ui/`、`plugin_ui/`）：
  - [x] **第一波**：`activity_ui.rs` + `history_ui.rs` + `version_tags.rs` → 独立 `ActivityPanel` + `ActivityPanelEvent`（删除 2 个分散文件与 5 个宿主字段）
  - [x] **第二波**：`oauth_ui.rs`（1,853 行）→ `oauth_ui/{mod,views,host,tests}.rs`（独立 `OAuthView` + `OAuthEvent` + `OAuthHostContext`，零反向引用）
  - [x] **第三波**：`websocket_ui.rs`（1,797 行）→ `websocket_ui/{mod,views,host,tests}.rs`（独立 `WebSocketView` + `WebSocketEvent` + `WebSocketHostContext`，保留 `swap_session` 兼容后台会话与独立窗口，零反向引用）
  - [x] **第四波**：`collection_ui.rs` + `collection_tree_ui.rs` + `tree_delete_ui.rs`（1,922 行）→ `collection_ui/{mod,views,host,tests}.rs`（独立 `CollectionTreeSidebar` + `CollectionTreeEvent` + `CollectionTreeHostContext`，移除 9 个分散宿主字段，零反向引用）
  - [x] **第五波 A**：`response_ui.rs`（1,042 行）+ `json_picker_ui.rs` 响应选取视图方法 → `response_ui/{mod,views,host,tests}.rs`（独立 `ResponsePanel` + `ResponsePanelEvent` + `ResponsePanelHostContext`，移除 21 个分散宿主字段，零反向引用）
  - [x] **第五波 B**：`request_config_ui.rs`（675 行）+ `pair_ui.rs` 表格状态与单测 → `request_config_ui/{mod,pairs,views,host,tests}.rs`（独立 `RequestConfigView` + `RequestConfigEvent` + `RequestConfigHostContext` + `PairTableContext`，移除 23 个分散宿主字段，分离 `row_subscriptions`/`table_subscriptions`，零反向引用）
  - [x] **第六波**：`plugin_ui/request_config.rs`（700 行）→ `plugin_ui/{before_actions,host}.rs`（独立 `BeforeActionsView` + `BeforeActionsEvent` + `BeforeActionsHostContext`，直挂 `RequestConfigView` Tab 5，消除 `before_actions_view` 临时通道与 `environment_settings` `RefCell`，3 个安装级设置辅助方法并入 `detail_extensions.rs`）；剩余 `impl Workbench` 文件（`request_editor.rs`、`request_execution.rs`、`request_window.rs`、`background_tasks_ui.rs`、`mcp_ui/`）均为薄 L1 协调/调度/RPC 层，不再持有独立 UI 视图。
  - [ ] `mcp_ui/`、`background_tasks_ui.rs`、`plugin_ui/`
- [x] **P2-API-2 清理反向耦合与补齐事件协议**：已将 `json_picker.rs` 拆分为纯 L3 `json_path.rs`（零 `use gpui`）与单向 L2 `json_picker_ui.rs`（`ExtractorCell` + `ExtractorCellEvent`），实现全 crate **0 处 `WeakEntity<Workbench>`**；并已确认 `directory_ui.rs`、`proxy_capture_ui.rs`、`request_preview_ui.rs`、`tool_history_ui/`、`version_diff.rs` 均为无反向引用的独立实体。

### 4.3 `crates/glint-agent`（宿主规模上限见 `xtask/architecture-baseline.txt`）

- [ ] **P2-AGENT-1 剩余整页与大型面板实体化**（接续已完成的 `WorkflowView`、`ExternalAgentView`、`McpView`、`MemoryView`、`SkillsView`）：
  - 已迁移 `ScheduleView` 与 `ScheduleSidebar`、`SshDialog`、`BackgroundTasksView`、`PartnerView` 与 `PartnerSidebar`。后台调度、伙伴工作线程与跨页任务跳转由宿主协调。
  - 待迁移 `provider_ui/`、`channels/ui.rs`、`git_ui.rs`、`project_ui.rs`、`edits_ui/`、`subagent_ui.rs`。
- [x] **P2-AGENT-2 消除子视图反向持有 `WeakEntity<AgentWorkspace>`**：
  - `edits_ui/file_diff.rs`（`FileDiff` + `Summary`）：全部改为 `FileDiffEvent` / `SummaryEvent` + 宿主订阅与 `stage_checked`/`stage_busy` 下推，并消除 `FileDiff::render` 内重入 `workspace.update(...)`。
  - `subagent_ui.rs`（`Summary`）：改为 `SubagentSummaryEvent::Open` + 宿主订阅，并顺带迁移至全局 `ActiveTheme`。
  - `terminal_ui/view.rs`（`TerminalView`）：改为 `TerminalHostContext` 下推 + `EditQuickCommand` 事件，统一收拢 `open_project_terminal` / `new_terminal_tab` / `project_actions.rs` 重复订阅到 `subscribe_terminal`。
  - **保留边界**：`project_files/bridge_adapter.rs`（`WorkspaceAgentBridge`，2 处，由 `project_files.rs` 注释提及）是 L1 跨 crate `glint_ide::bridge::AgentBridge`  trait 适配器（非子视图实体），刻意保留。
- [ ] **P2-AGENT-3 平铺目录治理**：`crates/glint-agent/src/` 现有 168 个文件高度平铺，逐步按子域归档为目录模块（如 `session/`、`tools/`、`partners/`、`projects/` 等）。

### 4.4 `crates/glint-ide`（`ProjectFiles` 92 字段，17 个 `impl` 文件共 10,465 行）

- [ ] **P2-IDE-1 独立子面板实体化**：
  - `workspace/lsp_ui.rs`（1,560 行）
  - `workspace/git_changes.rs`（1,343 行）
  - `workspace/search_panel.rs`（1,216 行）
  - `conflict_view.rs`（1,242 行）
  - `workspace/git_branch_history.rs`、`workspace/git_stashes.rs`、`workspace/git_log_view.rs`
- [ ] **P2-IDE-2 清理反向类型引用**：移除 `crates/glint-ide/src/lib.rs` 中残留的 `WeakEntity<AgentWorkspace>` 引用，保持 `glint-ide` 不感知上层宿主。

### 4.5 中小型工作台 crate 收敛

- [ ] **P2-MISC-1 `glint-mdeditor`**：拆解 `MarkdownWorkspace`（48 字段，`workspace/render.rs` 1,327 行）的大纲、搜索条、标签与预览工具栏为独立子视图实体。
- [ ] **P2-MISC-2 `glint-web`**：拆解 `WebWorkspace`（34 字段，6 个 `impl` 文件），消除 `actions_menu.rs` 的 `WeakEntity<WebWorkspace>`，规范 `dialogs_ui.rs` / `topbar_ui.rs`。
- [ ] **P2-MISC-3 `glint-app`**：将 `Applications`（9 个 `impl` 文件）的 `detail`、`doctor`、`jobs`、`sources`、`sidebar` 拆为独立 `*_ui` 实体；拆分 `backend/inventory.rs`（1,008 行）。
- [ ] **P2-MISC-4 `glint-req` & `glint-plugin-host`**：拆分 `crates/glint-req/src/lib.rs`（1,824 行）为 L1 `workbench.rs` + L2 `*_ui` + L3 领域模块；拆分 `crates/glint-plugin-host/src/ui/manager.rs`（1,102 行）。

---

## 5. P3：L3 零 `gpui` 纯化与“按名识层”命名规范对齐

### 5.1 清除 L3 领域/服务文件中的 `gpui` 泄漏

> 目标：严格遵循 [architecture.md](architecture.md) §1，L3 纯领域逻辑零 `use gpui`，支持毫秒级普通 `#[test]` 与跨端复用。

- [ ] **P3-1 `glint-agent` L3 纯化**：
  - `model.rs`（剥离 `gpui::ImageFormat` / `PastedImage`）
  - `storage.rs`（分离纯磁盘持久化与 `impl AgentWorkspace` 检查点调度）
  - `todo.rs`、`compaction.rs`、`titles.rs`、`memory_recall.rs`、`system_metrics.rs`、`agent_lsp.rs`
- [ ] **P3-2 `glint-api` L3 纯化**：
  - `post_actions.rs`
  - `request_execution.rs`（分离纯执行引擎与 `impl Workbench` 绑定）
  - `sse.rs`（将 `#[gpui::test]` 移至 UI 测试层）
- [ ] **P3-3 `glint-ide` L3 纯化**：
  - `go_definition.rs`（1,256 行）、`project_search_engine.rs`、`project_changes.rs`、`commit_diff.rs`、`bridge.rs` 抽离纯 Rust 引擎，仅在 L2 桥接 `gpui::Task` / `Context`。
- [ ] **P3-4 其他 crate L3 纯化**：
  - `glint-web/src/sessions.rs`、`glint-app/src/actions.rs`、`glint-plugin-host/src/host.rs`

### 5.2 补齐 L2 UI 文件的 `_ui` 后缀（对齐 [architecture.md](architecture.md) §2）

- [ ] **P3-5 按 crate 批量重命名缺失 `_ui` 后缀的视图文件**：
  - [x] **`glint-db`**：已完成全部旧文件清理（`panels.rs`、`cell_editing.rs`、`connection_dialog.rs`、`links.rs`、`tabs.rs`、`connections.rs`、`render.rs`），所有 L2 视图文件统一为 `*_ui` 后缀
  - **`glint-api`**：`mcp_result_view.rs`、`request_editor.rs`、`request_window.rs`、`version_diff.rs`、`version_history.rs`、`ui_helpers.rs`（已清理 `json_picker.rs`、`history_ui.rs`、`version_tags.rs`，`tool_history_sidebar.rs` 已迁入 `tool_history_ui/`）
  - **`glint-agent`**：`conversation_view.rs`、`file_preview.rs`、`trajectory.rs`、`project_actions.rs`、`workspace_chrome.rs`、`side_chat.rs`、`system_feed.rs`、`message_retry.rs`、`history_rows.rs`、`command_output.rs`、`commit_message.rs`、`outline.rs`、`quick_replies.rs`、`project_context.rs`、`project_grouping.rs`、`channels/ui.rs`
  - **`glint-ide`**：`conflict_view.rs`、`workspace/` 下各视图文件
  - **`glint-app`**：`detail.rs`、`doctor.rs`、`jobs.rs`、`list_view.rs`、`row_view.rs`、`sidebar.rs`、`sources.rs`
  - **`glint-web`**：`actions_menu.rs`、`dialogs.rs`、`harness.rs`、`topbar.rs`
  - **`glint-req`**：`source_dialog.rs`

---

## 6. P4：跨 Crate 宿主契约、全局配置中心与 L4 大文件治理

- [ ] **P4-1 统一宿主模块协议（`WorkbenchModule`）与工具注册协议（`AgentToolProvider`）**
  - 消除 `crates/glint-workbench/src/api_tools.rs:56` 的 `name.starts_with("glint_db_")` 与 `crates/glint-agent/src/api_tool_ui.rs:23` 的 `!name.starts_with("glint_db_")` 硬编码前缀分发。
  - 统一 `crates/glint-workbench/src/modules.rs` 的模块托管（split pane、服务停止收口）。
- [ ] **P4-2 全局响应式配置中心 & 后台服务 RAII 启停**（衔接 [architecture-modularization.md](architecture-modularization.md)）
  - 效仿 `ActiveTheme` Global 模式，将 `toc_style`、`md_content_width`、`diff_style` 等逐层透传的偏好收敛到全局 `WorkbenchSettings`。
  - 落地 `ManagedFeature` 生命周期句柄（LSP 子进程、Git 文件监听、系统指标采样），确保设置页关闭即刻释放资源。
- [ ] **P4-3 拆分 `gpui-glint` 剩余 >1,500 行大文件**
  - `src/components/file_preview/mod.rs`（1,857 行）
  - `src/components/text_entry.rs`（1,814 行）
  - `src/components/mermaid.rs`（1,785 行）
  - `src/components/composer/mod.rs`（1,719 行）与 `src/components/composer/render.rs`（1,663 行）
  - `src/components/code_card/source_syntax.rs`（1,567 行）
- [ ] **P4-4 工程红线专项巡检（`AGENTS.md`）**
  - 巡检所有 `.rounded(...).border_1().overflow_hidden()` 容器是否统一使用 `RoundedCard` / `rounded_corners_mask`；
  - 巡检所有面向用户的文件路径展示是否统一经由 `gpui_glint::paths::{display_path, display_full_path, display_relative_path}`；
  - 巡检所有工作区切换路径是否在替换前显式调用子实体 `stop_*` 服务收口。

---

## 7. 推荐推进节奏与统一验收基线

### 推荐节奏
1. **Sprint 1（止血 + 主题快赢）**：完成 **P0-1 / P0-2**（恢复全绿基线）与 **P1-1 / P1-2**（轻量与中型 crate 全局 Theme 收口）。
2. **Sprint 2（主题收官 + 标杆试点）**：完成 **P1-3 / P1-4**（彻底消除 `sync_theme` 瀑布）与 **P2-DB-1 ~ P2-DB-4**（沉淀四层改造模板）。
3. **Sprint 3+（大型 crate 渐进拆解 & 长期治理）**：参照 `glint-db` 与 `proxy_ui/` 范式分 PR 推进 **P2-API / P2-AGENT / P2-IDE / P2-MISC**，同步消化 **P3**（L3 纯化与命名对齐）和 **P4**（宿主契约、全局配置中心与 L4 大文件拆分）。

### 统一验收命令
- 全工作区编译检查：`cargo check --workspace`
- 组件库全特性单测：`cargo test -p gpui-glint --features "markdown,mermaid,diff,html,temporal,webview,video" --lib`
- 全工作区测试：`cargo test --workspace`
- 单 PR 约束：纯搬迁/纯拆分与行为变更分离，新增或重构出的单文件建议控制在 1,500 行以内。
