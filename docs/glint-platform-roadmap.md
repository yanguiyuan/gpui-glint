# Glint 平台改造实施路线图

[架构全景](glint-platform.md) · [工程规范](architecture.md) · [模块内部重构清单](refactoring-todo.md) · [配置与服务生命周期](architecture-modularization.md)

**基线**　2026-12-31，`glint-platform-arch` 工作区。M0 已迁入代码，M1 正在进行。以下按验收结果推进，尚未排定发布日期。勾选表示已有代码或验证记录。表内的接口名和包名是目标设计，允许在开发时调整。

**首版交付目标**　用户在同一工作区打开 Markdown 和 API 请求，把请求移到右栏，在左侧访问集合并在底部使用终端。重启恢复布局，关闭未保存请求时可以取消。开发者可以通过装配层关闭一个可选模块，旧工作区仍能打开。

## 1. 里程碑及前置关系

```mermaid
flowchart TD
    M0[M0 注册与双栏基础] --> M1[M1 装配与契约分离]
    M1 --> M2[M2 工作区与资源打开]
    M1 --> H[H 无界面 HTTP 引擎]
    M2 --> M3[M3 异构 Item 与 Tab]
    M3 --> M4[M4 分屏树与工具窗口]
    M3 --> API[API 请求迁移]
    H --> API
    M4 --> V1[首版联合验收]
    API --> V1
    V1 --> M5[M5 迁移其余内置模块]
    M2 --> Remote[远程后端验证]
    M5 --> M6[M6 外部扩展与发行]
    Remote --> M6
```

| 阶段 | 状态 | 阶段结束时可以演示的行为 |
| --- | --- | --- |
| M0 | 已迁入，原生窗口待手验 | 原有 20 个页面可导航，双栏和旧布局仍可用 |
| M1 | 代码已完成，实机待手验 | 关闭 Markdown 模块后宿主可编译启动，旧布局可打开；独立核心无业务依赖 |
| M2 | 代码已完成，实机待手验 | 通过资源标识定位文件和请求，切换工作区不串写结果 |
| M3 | 代码已完成，实机待手验 | 一个 Pane 内混排文件与请求 Tab，能移动、保存和取消关闭 |
| H | 代码已完成，实机待手验 | 同一请求经 GUI 与无界面入口得到等价结果 |
| M4 | 进行中（递归分屏树、Dock/ToolWindow 与跨窗移交协议已落地） | 左右、上下嵌套分屏，工具窗口可移动，重启可恢复 |
| M5 | 进行中（批次 A/B/C 已落地，剩余 D/E） | 数据库、Web、Agent、Git 等通过统一贡献接入 |
| M6 | 后续评估 | 外部扩展可独立启停和失败隔离，发行版可裁剪 |

## 2. M0 已有基础与缺口

- [x] [平台导航契约](../crates/glint-platform/src/lib.rs) 校验路由、导航 ID、保存 ID 和快捷键冲突。
- [x] [模块描述表](../crates/glint-workbench/src/application.rs) 统一 8 个业务模块及插件、设置的导航注册和挂载工厂。
- [x] [命令注册表](../crates/glint-platform/src/command.rs) 与[命令面板](../crates/glint-workbench/src/switcher.rs) 共享动作，覆盖导航和 11 条宿主命令。
- [x] [双栏模型](../crates/glint-platform/src/panes.rs) 管理历史、比例与交换，保留[旧状态文件](../crates/glint-workbench/src/state.rs)。
- [x] [ApiView](../crates/glint-api/src/api_ui.rs) 保留旧类型别名。[WebHostState](../crates/glint-web/src/hosting.rs) 统一主窗、独立窗口及遮挡语义。
- [x] [架构检查](../xtask/src/main.rs) 覆盖平台依赖方向及 API 根实体规模。现有[基线](../xtask/architecture-baseline.txt) 仍保留历史例外。
- [ ] 手工验证 Windows WebView2 弹出、主窗菜单、收回、关闭和重开，核对输入焦点及滚动状态。

原实现提交 `fcedc65` 在独立副本验证过 339 项测试，6 项按配置忽略。迁入目标 worktree 后已核对源码一致性，重跑默认编译与架构检查。记录只适用于该基线，不代表后续里程碑通过。

**尚存耦合**　工作台的 Cargo 依赖仍列出业务包。`Route`、`ModuleKind`、`ModuleDescriptor::mount` 仍引用具体实现。`ApiView` 集中持有部分请求、工作区和插件状态。当前 PaneGroup 仅有主副栏，导航历史也不能替代 Tab 模型。以上分别由 M1、M2、M3 和 M4 收敛。

## 3. M1 装配与契约分离

| 顺序 | 代码入口 | 交付物 | 验收与回退 |
| --- | --- | --- | --- |
| 1.1 固化兼容行为 | [navigation.rs](../crates/glint-workbench/src/navigation.rs)、[state.rs](../crates/glint-workbench/src/state.rs)、[boot.rs](../crates/glint-workbench/src/boot.rs) | 旧双栏 JSON 样本、别名和模块缺失测试，记录所有跨模块调用 | 主副页、隐藏入口、快捷键顺序一致。测试先行，不改运行路径 |
| 1.2 拆出装配边界 | [main.rs](../crates/glint-workbench/src/main.rs)、[modules.rs](../crates/glint-workbench/src/modules.rs)、[Cargo.toml](../crates/glint-workbench/Cargo.toml) | 保持二进制名称，抽出应用组装入口、窗口宿主和可注入的注册表 | 空注册表可挂载空工作台。旧入口继续调用适配器 |
| 1.3 统一贡献类型 | [glint-platform](../crates/glint-platform/src/lib.rs) | FeatureId、工厂上下文、命令作用域、撤销句柄和注册错误 | 工厂签名不包含具体 Workbench。重复 ID 在创建窗口前报错。旧导航经适配器接入 |
| 1.4 Markdown 试点 | [glint-mdeditor](../crates/glint-mdeditor/src/lib.rs)、[cli_open.rs](../crates/glint-workbench/src/cli_open.rs) | 将导航、外部打开和挂载放入 Markdown 贡献，增加可选编译开关 | 启用时双击文件可打开。禁用时不编译 Markdown，旧布局有可恢复提示。可切回旧工厂 |
| 1.5 收紧依赖检查 | [xtask](../xtask/src/main.rs) 与 CI | 分别检查宿主核心、应用入口和可选模块依赖，覆盖完整与精简构建 | 新增示例模块仅改装配清单与自身 crate。禁止通过扩大豁免消除失败 |

### 本阶段交付记录

- [x] 旧布局样本覆盖别名、同模块双栏、缺失页面、隐藏项和快捷键空位。禁用模块后，启动优先恢复可用副栏，精简版独立保存布局。
- [x] [应用装配入口](../crates/glint-workbench/src/application.rs) 统一启动、模块清单、预加载与窗口创建，保留二进制名称。启动视图只处理加载结果、重试和恢复。
- [x] [平台描述符](../crates/glint-platform/src/lib.rs) 在挂载前校验功能 ID、页面归属、首页、分屏回退目标和导航冲突。
- [x] [Markdown 适配器](../crates/glint-workbench/src/application/markdown.rs) 集中声明入口、挂载编辑器和打开外部文件。CI 对关闭 Markdown 的构建执行测试并检查依赖树。
- [ ] 实机验证默认版文件关联与精简版恢复提示。现有安装包仍面向默认版。
- [x] 将挂载回调收窄为服务与事件接口（[application/factories.rs](../crates/glint-workbench/src/application/factories.rs)），抽出零业务依赖的 [glint-workbench-core](../crates/glint-workbench-core/src/lib.rs) 管理窗口级视图所有权与注销，移除 `Workbench` 中 8 个具体业务视图字段并收紧 `xtask` 字段基线。补充空工作台窗口挂载、命令/视图贡献撤销与独立核心依赖隔离检查。

具体业务模块完全移出核心要等 M5。M1 先把新核心和兼容适配层分开。Cargo 依赖按包生效，若核心和二进制仍同包，必须先把核心提取成独立包，才能用依赖图证明隔离。

## 4. M2 工作区、资源与任务

- [x] 在 [glint-platform/src/workspace.rs](../crates/glint-platform/src/workspace.rs) 与 [resource.rs](../crates/glint-platform/src/resource.rs) 定义 `WorkspaceId`、`WindowId`、`ResourceId`、`ResourceLocation`、`ItemId`、`WorkspaceGeneration`、`WorkspaceSession` 与 `OpenerRegistry`（含外部调用策略与前缀路由），并已在 [resources.rs](../crates/glint-workbench/src/resources.rs)、[main.rs](../crates/glint-workbench/src/main.rs) 与 [modules.rs](../crates/glint-workbench/src/modules.rs) 接入工作台运行期（`open_resource` 与外部 Markdown 打开统一走 `OpenerRegistry`）。
- [x] 在 [workspace.rs](../crates/glint-platform/src/workspace.rs) 定义 `LayeredConfig`（Window > Workspace > User），在 [snapshot.rs](../crates/glint-platform/src/snapshot.rs) 落地版本化 `LayoutSnapshot` v2（内存迁移 v1、校验后原子写入、保留未知模块与未来版本），并在 [state.rs](../crates/glint-workbench/src/state.rs) 补齐 v1→v2 转换。
- [x] 在 [workspace.rs](../crates/glint-platform/src/workspace.rs) 落地 `WorkspaceServiceRegistry`、`WorkspaceTaskId` 与 `WorkspaceCancelToken`（按工作区持有连接、订阅、在途任务与取消句柄），并在 [items.rs](../crates/glint-workbench/src/items.rs)、[tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs) 与 [boot.rs](../crates/glint-workbench/src/boot.rs) 将 `WorkspaceSession` 接入多工作区切换、旧独占服务自动停用取消与运行期异步任务代次校验。
- [x] 在 [command.rs](../crates/glint-platform/src/command.rs) 落地 `CommandScope`、`CommandCaller`、`CommandContext`、`CommandRule` 与 `authorize` 权限检查，并已将 [switcher.rs](../crates/glint-workbench/src/switcher.rs) 命令面板执行路径统一接入 `authorize_command`。

**验收**　两个工作区存在同名请求时互不覆盖。A 的慢请求在切换到 B 后完成，不会改写 B。取消切换保留 A，加载 B 失败可重试。恢复旧版、损坏、缺失模块和未来版本快照均有测试。

**回退**　新旧快照分开保存，切回旧读取器时不覆盖新版本。运行期继续接受旧页面 ID。

## 5. M3 异构 Tab 与 API 适配

- [x] 在 [glint-platform/src/item.rs](../crates/glint-platform/src/item.rs) 落地 `ItemHandle`、`ItemRegistry`、`CloseAction`/`CloseDecision` 与 `SaveError`，在 [glint-workbench-core/src/pane.rs](../crates/glint-workbench-core/src/pane.rs) 实现异构 `Pane` 与 `TabWorkspace`（MRU 焦点恢复、置顶/拖拽排序、跨栏移动保留 `ItemId` 与视图状态、共享文档仅最后一个脏视图触发关闭提示、保存失败保留视图），并在 [items.rs](../crates/glint-workbench/src/items.rs) 聚合 `PlatformHostState` 与 `LegacyRouteItem` / `MarkdownResourceItem` 适配器接入 `Workbench`。
- [x] 在 [glint-api/src/request_item_ui.rs](../crates/glint-api/src/request_item_ui.rs) 实现 `RequestDraftModel`、`RequestItemView`、`RequestExecutionSlot` 与 `ApiRequestItem`（草稿、执行实例与视图选择分离；复制视图分配新 `ItemId` 共享草稿；`glint-http` 执行、取消、轨迹与历史记录单次写入）。
- [x] 将 `Workbench` 渲染层 TabBar 与脏文档关闭确认弹窗（[tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs)）接入 `PlatformHostState::tabs`，支持点击切换并恢复 `FocusHandle`、保存/不保存/取消与保存失败错误提示，并同步原生 WebView 遮挡状态；无打开 Tab 时无缝回退至原有路由视图。
- [x] 已打通左栏 API 集合（`api.collections`）与历史（`api.history`）工具窗口双击直接打开/复用 `ApiRequestItem`（[tool_windows_ui.rs](../crates/glint-workbench/src/tool_windows_ui.rs)）、主窗关闭时的跨 Pane 脏文档去重合并确认弹窗（[boot.rs](../crates/glint-workbench/src/boot.rs)、[tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs)），以及 `ItemHandle::trigger_primary_action` + `Ctrl+Enter` 按当前聚焦 Item 分发（[item.rs](../crates/glint-platform/src/item.rs)、[request_item_ui.rs](../crates/glint-api/src/request_item_ui.rs)、[main.rs](../crates/glint-workbench/src/main.rs)）。

**验收**　同栏混排文档与请求，拖拽后输入和撤销记录仍在。保存失败、取消关闭、重复打开、关闭活动 Tab、最后一个 Tab 关闭和多窗口恢复均覆盖。按 Ctrl + Enter 只触发当前视图。

**回退**　单独关闭新请求编辑器入口，恢复 ApiView 适配器。共享草稿格式保持兼容，禁止双重发送。

## 6. H 无界面执行引擎

1. [x] 盘点 [request_execution.rs](../crates/glint-api/src/request_execution.rs) 与 [http.rs](../crates/glint-api/src/http.rs)，在 [glint-http](../crates/glint-http/src/lib.rs) 建立零 GPUI 依赖的无界面执行引擎（`RequestSpec`、`ExecutionContext`、`ExecutionResult`、`CancelToken`、变量/凭据窄接口、重定向追踪、敏感头脱敏、断言），并由 `xtask` 强制约束不得依赖 UI 包。
2. [x] 在 [glint-api/src/http.rs](../crates/glint-api/src/http.rs) 提供 `PreparedRequest::to_http_spec()` / `to_http_proxy()` 桥接与 `HttpErrorKind` 错误映射，并在 [glint-http/src/sse.rs](../crates/glint-http/src/sse.rs) 与 [glint-http/src/lib.rs](../crates/glint-http/src/lib.rs) 落地有界 UTF-8 `SseBuffer` 与 `HttpEngine::execute_stream` / `execute_stream_with_client`；已将全部 `execute_stream(request, progress)`（非流式与 GUI SSE 流式、50ms 节流推送、取消与断连保留部分内容、超时放行）统一收口至 `glint-http`，删除 `glint-api/src/http.rs` 旧流式重复实现，`glint-http`（5 项）、`glint-api` `sse::tests`（3 项）与 `http::tests`（17 项）全部通过。
3. [x] 在 [glint-http/src/lib.rs](../crates/glint-http/src/lib.rs) 补齐同步无界面入口 `HttpEngine::execute_blocking`（兼容普通线程与 Tokio 运行期），并将 [oauth.rs](../crates/glint-api/src/oauth.rs) 的 OAuth Token 交换/刷新（强制校验证书、禁止重定向、128 KiB 响应上限与代理复用）迁移至 `glint-http`，移除 `ProxySettings::apply_blocking` 遗留阻塞客户端路径；配合已接入的 GUI 请求、SSE 流式与前置触发器（[triggers.rs](../crates/glint-api/src/triggers.rs)），`glint-api` 线上 HTTP 执行与认证已统一收口至单一 `glint-http` 引擎，`oauth::tests`（11 项）与 `triggers::tests`（3 项）全部通过。

**验收**　用同一套样例核对请求方法、请求体、重复响应头、代理、重定向、断言、取消和超时。无 UI 测试直接运行。对比两条路径使用模拟服务，线上请求只走一条路径。

**回退**　按入口切换旧执行适配器，保留统一的结果模型和历史格式。

## 7. M4 分屏树与工具窗口

- [x] 在 [glint-workbench-core/src/split_tree.rs](../crates/glint-workbench-core/src/split_tree.rs) 实现递归 `PaneNode` / `SplitTree`（支持现有双栏映射、左右/上下递归嵌套分屏、可视区域比例钳制、空叶自动合并且根至少保留 1 个 Pane、叶子交换与 `SnapshotNode` 导出），并已接入 `PlatformHostState` 与 [tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs) 递归渲染。
- [x] 在 [glint-platform/src/dock.rs](../crates/glint-platform/src/dock.rs) 与 [glint-workbench-core/src/dock.rs](../crates/glint-workbench-core/src/dock.rs) 落地 `ToolWindowHandle`/`ToolWindowRegistry`、`DockState` 与 `DockLayout`（左/右/底停靠、尺寸钳制、隐藏保留会话、跨侧移动不重建视图、运行中进程关闭确认、`DockSnapshot` 持久化与恢复），并在 [tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs) 渲染停靠面板。
- [x] 在 [glint-workbench-core/src/handoff.rs](../crates/glint-workbench-core/src/handoff.rs) 实现 `CrossWindowHandoff` 协议（先隐藏原生子窗口、再建立目标、移交实体、最后释放原位置，失败自动回滚并恢复原生可见性）。
- [x] 在 [tool_windows_ui.rs](../crates/glint-workbench/src/tool_windows_ui.rs) 将 4 个内置业务工具窗口（左栏 `api.collections` 集合、`api.history` 历史；底栏 `tool.terminal` 项目终端含运行进程检测、`tool.git_log` Git 日志）注册入 `DockLayout`，并在 [tab_bar_ui.rs](../crates/glint-workbench/src/tab_bar_ui.rs) 补齐多工具切换栏与 `ResizableDivider::horizontal/vertical` 递归分屏树拖拽调节手柄。
- [ ] 多 DPI 实机回归验证，并在 M5 将各业务工具窗口面板替换为独立领域子视图。

**验收**　在不同 DPI 的窗口间拖拽、移动焦点和工具窗口。测试失败回滚、重启恢复、单栏交换、隐藏工具、原生浮层和重复挂载。空工作区与已恢复工作区都能打开首个 Item。

**回退**　保留双栏渲染和旧快照。新树无法恢复时展示可重试入口，不丢弃原快照。

### 首版联合验收剧本

| 步骤 | 操作 | 通过条件 |
| --- | --- | --- |
| 1 | 打开含历史 API 路由的旧工作区，打开 Markdown 与请求 | 两种 Tab 可共存，集合仅挂载一次 |
| 2 | 把请求移到右侧并修改参数，在底部打开终端 | 草稿保留，快捷键跟随焦点，终端不截获请求动作 |
| 3 | 发送到模拟服务，查看重定向轨迹，再取消一条慢请求 | 结果可追踪，取消后无延迟覆盖，历史无重复 |
| 4 | 尝试关闭窗口并取消，随后保存、关闭、重新打开 | 取消不丢数据，重启恢复活动页、比例和停靠位置 |
| 5 | 使用精简构建打开同一工作区，再恢复完整构建 | 缺失模块可跳过，恢复后原引用仍有效 |

## 8. M5 迁移其余内置模块

| 批次 | 复用现状 | 目标与独立验收 |
| --- | --- | --- |
| A | glint-db、glint-web（已完成） | [QueryItem / TableItem](../crates/glint-db/src/items_ui.rs) 与 [BrowserItem](../crates/glint-web/src/browser_item_ui.rs) 已接入 `ItemRegistry` 与 `OpenerRegistry`；重开不自动执行 SQL，原生窗口移交与回滚不丢会话 |
| B | glint-ide、glint-agent（已完成） | [EditorItem / ProjectTreeToolWindow / GitToolWindow](../crates/glint-ide/src/items_ui.rs) 与 [AgentSessionItem / TerminalToolWindow](../crates/glint-agent/src/items_ui.rs) 已分别注册；审查跳转文件走 `glint://ide/workspaces/.../files/...?line=N&col=M` 资源定位，隐藏终端不停止进程 |
| C | glint-req、glint-review、glint-app（已完成） | 在 [command.rs](../crates/glint-platform/src/command.rs) 落地 `FeatureCommandBus`，并在 [items.rs](../crates/glint-workbench/src/items.rs) 注册 `req.*`、`review.*`、`app.*` 跨模块命令；停用任一模块仅拦截其命令，其余工具继续正常运行 |
| D | glint-vault、glint-plugin-host、设置（已完成） | 在 [service.rs](../crates/glint-platform/src/service.rs) 落地 `SharedServiceRegistry` 确保 `vault` / `plugin_host` 单一唯一实例；[state.rs](../crates/glint-workbench/src/state.rs) 与 [resources.rs](../crates/glint-workbench/src/resources.rs) 兼容恢复旧密码箱、插件与设置别名及 `glint://vault|plugins|settings` URI；[settings_registry.rs](../src/components/settings_registry.rs) 与 [settings_ui.rs](../crates/glint-workbench/src/settings_ui.rs) 支持按 `owner_id` 注销扩展并在禁用时清理全部 GPUI 订阅 |
| E | 工作台核心与应用装配（已完成） | 已移除 `Workbench` 上 `vault` / `plugin_host` 直接业务字段改由 `SharedServiceRegistry` 统一获取，将 `SettingsWorkspace::unregister_owner` 与 `FeatureCommandBus` 接入真实运行期路径并清除对应 `dead_code` 抑制；`glint-workbench-core` 依赖图仅含 `glint-platform` + `gpui`（零内置功能包依赖）并通过 `xtask arch-check` |

每批按模块保留旧挂载适配器。先通过功能等价测试，再清理旧入口与对应架构例外。DbWorkbench 等历史类型根据实际职责迁移，单纯重命名不算完成。

## 9. 远程工作区与 M6 扩展

**远程验证可从 M2 后开始**。先做 Windows 本地和 WSL 的同一套文件读写、目录监听、终端启动及工作目录测试，再评估 SSH 与容器。断开连接后停止远程任务并保留草稿。连接不可用时不把远程写入降级为本地写入。

**外部扩展按需求逐步开放**。优先复用插件宿主和分发协议。先把命令、设置和受限资源访问接入独立进程，再评估 WASM、LSP 和 DAP 适配。验证协议不兼容、进程崩溃、权限撤回和升级失败。扩展可单独禁用或回滚，内置模块仍可使用。市场发布和新远程后端需单独评审。

## 10. 每批交付检查

- [ ] 合并前运行[Windows 验证命令](glint-platform.md#windows-验证)，额外检查 `cargo check --locked -p glint-workbench --no-default-features`。关闭默认特性只验证已有开关，不能替代 M1 的模块裁剪测试。
- [ ] 运行受影响 crate 的测试。涉及渲染、焦点、原生窗口或多显示器时记录手工结果和未验证环境。
- [ ] 比较冷启动到首个可交互窗口、首次打开工具、恢复工作区、空闲内存和关闭后残留任务数。使用相同机器、构建配置与示例数据，先记录基线，再决定性能阈值。
- [ ] 更新本页勾选状态、变更提交、兼容样本和回退入口。模块内部拆分记入[现有清单](refactoring-todo.md)，避免重复统计。

下一次评审重点是 **M2（工作区模型、ResourceId 打开器与代次隔离）** 与 **H（无界面 HTTP 执行引擎）**。M1 的代码与离线验证均已完成，实机窗口与文件关联回归可在合并前统一执行。

