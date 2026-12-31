# gpui-glint 架构与命名规范

本文档定义 `gpui-glint` 工作区（根组件库 `gpui-glint` 与各业务工作台 crate）的**四层单向架构**、**GPUI 视图实体通信模式**与**按名识层命名规范**，适用于新功能开发与历史巨石模块重构。

[平台架构全景](glint-platform.md) 说明目标架构、目录与接口设计。[实施路线图](glint-platform-roadmap.md) 列出里程碑、验收条件和回退方案。

## 1. 四层单向架构

依赖方向**只能从上往下**，严禁反向依赖或跨层直接修改内部状态：

```
L1 Shell / Coordinator（薄协调层）
        │  push down (set_* / reset_* / select_*)
        ▼  emit up   (EventEmitter<*Event>)
L2 Feature View（独立 GPUI 视图实体：View + 局部 ViewModel）
        │
        ▼
L3 Domain / Service（纯 Rust 领域模型、规则与 I/O，零 GPUI 依赖）
        │
        ▼
L4 Foundation / UI Kit（gpui-glint 通用视觉与交互原语，零业务概念）
```

### L1 Shell / Coordinator 层（薄协调层）
- **定位**：应用壳子与顶层协调器（如 `glint-workbench`、兼容期的 API 根实体 `ApiView` 与 `shell_ui.rs`）。
- **职责**：持有跨页面共享的 `Workspace` 数据与应用级后台服务（如 `mcp_server`、`updater`）；负责页面路由、主题下发、订阅子视图事件、触发 SQLite 持久化以及跨模块联动（例如删除代理时清理环境绑定）。
- **禁区**：不编写具体页面的表单渲染、局部校验、临时弹窗状态与行增删逻辑。

### L2 Feature View 层（独立 GPUI 视图实体）
- **定位**：各业务页面、配对侧边栏与独立弹窗（参考范式：`crates/glint-api/src/proxy_ui/`、`mcp_history_ui/`、`curl_ui.rs`）。
- **职责**：实现 `Entity<T> + gpui::Render + EventEmitter<...Event>`。独占本页表单草稿、`TextEntry` / `DataTable` / `ScrollHandle`、局部 `error`、行 ID、页面级异步 `Task` 和菜单/弹窗开关，由宿主通过 `.child(self.feature.clone())` 直接挂载。
- **主视图与侧边栏配对**：当某个功能同时包含侧边栏与主工作区时，所有状态归属主实体 `Entity<FeatureView>`；侧边栏封装为轻量 `Entity<FeatureSidebar>`，仅持有 `view: Entity<FeatureView>` + `cx.observe(&view, |_, _, cx| cx.notify())`，在 `Render::render` 中委托 `self.view.update(cx, |v, cx| v.render_sidebar(cx))`。

### L3 Domain / Service 层（纯 Rust，零 GPUI 依赖）
- **定位**：数据结构、业务规则校验、SQLite 持久化、网络/代理/MCP/脚本引擎、模板与 Diff 算法（如 `model.rs`、`environment.rs`、`storage.rs`、`workspace_service.rs`、`http.rs`、`oauth.rs`、`curl.rs`、`proxy_service/`、`glint-runtime`、`glint-plugin`、`glint-req`）。
- **硬性约束**：**禁止 `use gpui`**。保证核心逻辑可在毫秒级普通 `#[test]` 中验证，并直接复用于 CLI、MCP Server 与后台任务。

### L4 Foundation / UI Kit 层（通用组件库）
- **定位**：根目录 `gpui-glint`（`RoundedCard`、`DataTable`、`TextEntry`、`Select`、`ConfirmPopover`、`ResizableDivider`、`ToastHost`、`paths`、`theme`）。
- **硬性约束**：**零业务概念**，禁止出现请求、环境、代理、集合、OAuth、MCP 等业务术语或数据结构。

---

## 2. 按名识层命名规范

目标是只看**路径、文件名、类型后缀与方法前缀**，即可明确所属层级与依赖边界。

### 2.1 分层命名总览

| 层级 | 模块 / 文件命名 | 核心类型后缀 | 一眼识别特征 |
| --- | --- | --- | --- |
| **L1 Shell / Coordinator** | `workbench.rs`、`shell_ui.rs`、`hosting.rs`、`theme_ui.rs`、`commands.rs` | `*Workbench`、`HostShell`、`HostStatus`、`Page` | 无具体业务页面前缀，只管全局壳子、路由与协调 |
| **L2 Feature View** | `<feature>_ui/` 或 `<feature>_ui.rs`（**必带 `_ui`**） | `<Feature>View`、`<Feature>Sidebar`、`<Feature>Dialog`、`<Feature>Panel`、`<Feature>Event` | 实现 `gpui::Render` / `EventEmitter`，内部表单草稿用 `pub(super) *Input` |
| **L3 Domain / Service** | `<domain>.rs`、`<domain>_service/`、`storage.rs`（**严禁 `_ui`**） | 领域名词（`ProxyProfile`、`Request`）或 `*Service` / `*Store` / `Running*` / `Session` | 纯 Rust，**零 `use gpui`**，无任何 `View`/`Dialog`/`Input` 字样 |
| **L4 Foundation / UI Kit** | `src/components/<widget>.rs`、`src/theme/`、`src/paths.rs` | 通用控件名（`RoundedCard`、`DataTable`、`TextEntry`、`ConfirmPopover`、`*Event`） | **零业务前缀** |

### 2.2 L2 Feature View 子目录固定角色

当单个 `<feature>_ui.rs` 超过 ~500–600 行时，按职责拆分为 `<feature>_ui/` 目录：
- `mod.rs`：`<Feature>Event`、`<Feature>View`、`<Feature>Sidebar` 定义、`impl Render` / `impl EventEmitter`、对外 API 与核心 CRUD。
- `views.rs`（或 `<area>_view.rs`，如 `settings_view.rs`、`hosts_and_sidebar.rs`）：纯布局与渲染拆分。
- `dialog.rs`：模块专属弹窗或模态框。
- `ops.rs` / `listener.rs`：页面级异步 `Task`、本地监听、证书或文件 I/O 编排。
- `tests.rs`：模块内单测与 `#[gpui::test]`。

### 2.3 方法前缀与数据流方向

- **宿主下发（Push down）**：`set_*`（`set_theme`、`set_bound_environments`、`set_host_status`）、`reset_*`（`reset_profiles`）、`select_*`（`select_editing`）
- **宿主只读查询**：`has_unsaved_*`、`*_drafts`、`is_*_busy` / `*_busy`、`running_*`
- **生命周期收口**：`stop_*`（`stop_all_services`）、`cancel_*`、`clear_*`
- **实体内部渲染**：`render_workspace`、`render_sidebar`、`render_*_card`、`render_*_dialog`

---

## 3. 数据流、借用安全与生命周期

1. **单向数据流（Push down, Emit up）**
   - 宿主通过显式方法将只读快照或配置推送到子实体；子实体通过 `EventEmitter<*Event>` 上报业务事件（如 `ProfilesChanged`、`ProfileDeleted`、`Notice`、`Toast`、`Closed`），由宿主在 `cx.subscribe` 中统一落盘与联动。
2. **严禁重入借用**
   - **禁止**在子实体的 `Render::render` 或渲染路径回调中回读/更新宿主 `Workbench`（GPUI 在宿主借用期间重入会直接 panic）。
3. **跨模块控件归属**
   - 表单控件归“渲染并直接消费它”的模块所有（例如每个环境的代理绑定下拉属于 `environment_ui`，不属于 `proxy_ui`）。
4. **Task 归属与工作区切换收口**
   - 页面级异步任务放在对应 `FeatureView` 内随视图销毁；应用级常驻服务（如 `mcp_server`）挂在顶层宿主上。
   - 在工作区切换（`*self = next`）前，必须显式调用子实体停止方法（如 `stop_all_services(cx)`），不要依赖 GPUI `Entity` 的延迟 drop 时机释放端口或线程。
5. **可替换读取与写入**
   - 列表、详情等独立读取各自持有一个 `gpui_glint::components::TaskSlot`。启动时用 `begin()` 取得代号，再用 `attach` 绑定任务。缓存等中间结果先检查 `is_current`，最终结果先检查 `finish`，过期的成功和错误都应丢弃。加载指示直接读取 `is_loading()`。
   - 切换上层对象时对下级读取调用 `cancel()`，同时清理不再适用的内容。即使用户从 A 切到 B 又回到 A，第一轮 A 的结果也不能覆盖新请求。可参考 `glint-req` 的数据源、列表与详情联动。
   - 取消 GPUI 任务无法撤销已经执行的外部操作。写入应单独管理提交顺序和完成通知，刷新时核对当前选择，避免将用户带回提交时的页面。
   - `glint-agent/src/schedule_ui` 展示了页面与常驻任务的分工。日历视图负责刷新和编辑，侧栏观察视图，宿主持有调度器。切页后调度器仍需运行。

---

## 4. 测试规范

- **L3 Domain 层**：优先编写无 GUI 依赖的普通 `#[test]`，覆盖解析、校验、迁移与边界条件。
- **L2 Feature View 层**：使用 `#[gpui::test]` 验证交互、布局边界（`debug_bounds`）、滚动与确认弹窗。
- **EventEmitter 副作用验证**：在 GPUI 测试中，子实体的状态变更必须放在独立的 `child.update(window, ...)` 中，之后再通过 `host.update(window, ...)` 或 `host.read_with(window, ...)` 断言宿主状态，因为订阅回调在外层 `update` 返回后才 flush。

---

## 5. 反模式与命名红线（Code Review 必查）

- ❌ 把 `impl Workbench` 按文件拆散当成模块化完成；`*_ui` 对外继续新增 `State` + `impl Workbench`（旧形态仅允许逐步迁出，禁止新增）。
- ❌ 不带 `_ui` 的 L3 文件出现 `use gpui`。
- ❌ L4 根 crate `gpui-glint` 中出现业务名词（`Proxy*`、`OAuth*`、`Env*`、`Mcp*`、`Request*`）。
- ❌ L2 子实体中出现 `Workbench` 类型引用或在 `render` 中反向更新宿主。
- ❌ 多个功能页面共享同一份 `error: Option<String>` 或 `next_row: u64`。

## 6. 架构增量检查

在仓库内运行 `cargo xtask arch-check`，CI 使用同一命令。规则测试使用 `cargo test -p xtask --locked`。检查读取 Cargo 元数据和各包 `src` 下的 Rust 语法树，不启动 GPUI。

- **依赖方向**。检查普通本地依赖，包含可选依赖。允许工作台装配、依赖 `glint-runtime` 和 UI 模块使用 `gpui-glint`。其他边按包名逐对审核。
- **领域边界**。检查 `glint-runtime`、`glint-plugin`、`glint-plugin-registry` 及业务包中 `domain`、`model`、`storage`、`database`、`repository`、`runner`、`*_service` 模块及其子目录，排除 `*_ui`。检查直接的 GPUI、平台及组件库引用，保留 `gpui_glint::paths` 与 `gpui_glint::process` 工具路径。
- **命名与宿主规模**。业务包的非宿主顶层 `Render` 实现放入 `*_ui` 文件或目录。根组件库检查第 5 节列出的类型前缀。`ApiView` 及以 `Workspace` 或 `Workbench` 结尾的宿主超过 40 个字段或 1 个固有实现块时，按存量上限检查。

`xtask/architecture-baseline.txt` 按依赖边、文件与引用库、类型或宿主计数记录存量。失败时优先修正新增代码。迁移后在同一变更中删除已消除的条目、调低计数。确需增加例外时在评审中说明原因。工具不展开宏、不解析间接重导出，也不能判断运行时借用和服务生命周期，仍需按第 3、5 节评审。
