# gpui-glint 架构重构分析与 Roadmap TodoList

- **代码仓库**：`gpui-glint`
- **评估日期**：2026-12-23
- **核心目标**：收敛重复 UI 模式、拆解 `AgentWorkspace` 上帝对象、理顺 `glint-agent` 与 `glint-ide` 职责边界，并将超大单文件按职责演进为可维护的模块目录。

## 1. 现状盘点：代码规模与架构热点

### 1.1 各 Crate 代码量分布

| 目录 / Crate | 文件数 | 总行数 | 定位与现状说明 |
| :--- | ---: | ---: | :--- |
| `crates/glint-agent` | 119 | 102,621 | 体积最大，混杂对话、工作流、Provider、外部 Agent、终端与 IDE 桥接逻辑 |
| `src` | 121 | 91,712 | 基础组件库与主入口，部分核心渲染组件接近万行 |
| `crates/glint-api` | 75 | 60,645 | API/MCP 工具、插件与环境管理 |
| `crates/glint-ide` | 52 | 26,438 | IDE 工作区、文件树、Diff 与冲突处理（已承接部分原 `glint-agent` 职责） |
| `crates/glint-db` | 8 | 5,714 | 本地持久化与存储层 |
| `crates/glint-mdeditor` | 5 | 4,912 | Markdown 编辑器（主要逻辑集中在单一 `workspace.rs`） |
| `crates/glint-req` | 5 | 3,923 | 需求管理模块 |
| `crates/glint-vault` | 7 | 3,405 | 凭据与密钥管理 |
| `crates/glint-workbench` | 9 | 2,995 | 顶层导航与工作台框架 |

### 1.2 超大单文件热点（2,000+ 行）

| 文件路径 | 行数 | 主要问题与拆分方向 |
| :--- | ---: | :--- |
| `src/components/code_card.rs` | 9,909 | 词法高亮、选区/复制、折行布局与渲染逻辑高度耦合 |
| `src/components/document.rs` | 8,882 | 文档解析、块级布局、选区与交互全部堆叠在单文件 |
| `crates/glint-agent/src/app_tools_ui.rs` | 6,416 | 应用工具 UI 与状态编排过于集中 |
| `crates/glint-agent/src/edits_ui.rs` | 6,185 | 变更审核、Diff 展示与操作逻辑耦合，且含跨 crate 测试编译报错 |
| `crates/glint-agent/src/lib.rs` | 5,049 | `AgentWorkspace` 拥有 81 个字段，`impl` 散落于 50 个文件 |
| `src/components/composer.rs` | 4,551 | 输入框、附件、命令补全与工具栏混写 |
| `crates/glint-mdeditor/src/workspace.rs` | 4,434 | 编辑器状态、工具栏、大纲与预览集中在单文件 |
| `crates/glint-agent/src/provider.rs` | 4,336 | 多厂商协议适配与配置逻辑未按厂商子模块拆开 |
| `crates/glint-api/src/plugins.rs` | 4,293 | 插件清单解析、加载生命周期与运行时调用混杂 |
| `crates/glint-agent/src/provider_ui.rs` | 4,184 | 挂载在 `AgentWorkspace` 上的大型设置页 |
| `src/components/file_preview.rs` | 4,162 | 多格式预览逻辑集中 |
| `crates/glint-agent/src/terminal_ui.rs` | 3,888 | 终端 UI、快捷指令菜单与右键菜单仍滞留在 `glint-agent` |
| `crates/glint-ide/src/workspace.rs` | 3,686 | IDE 主视图状态与子面板渲染偏重 |
| `src/components/diff_card.rs` | 3,638 | Diff 渲染、行号与交互逻辑偏大 |
| `crates/glint-agent/src/external_agent/acp.rs` | 3,427 | ACP 协议握手、流式消息与进程管理偏长 |
| `src/components/git_graph.rs` | 3,262 | 提交图绘制、详情面板与交互混写 |
| `crates/glint-api/src/plugin_ui.rs` | 2,832 | 插件市场与配置页偏大 |
| `crates/glint-db/src/lib.rs` | 2,756 | Schema、迁移与各领域 CRUD 全部集中在 `lib.rs` |
| `crates/glint-agent/src/projects_page.rs` | 2,378 | 项目列表、状态与操作逻辑偏重 |
| `crates/glint-agent/src/workflow_ui.rs` | 2,376 | 完整工作流编排页直接挂在 `AgentWorkspace` 上，且单元测试为 0 |
| `crates/glint-api/src/environment_ui.rs` | 2,362 | 环境变量管理视图偏大 |
| `src/components/prompt_editor.rs` | 2,273 | 多行编辑、行号、布局测量与键盘处理集中 |
| `src/components/table.rs` | 2,155 | 表格虚拟化、列宽与排序逻辑集中 |
| `crates/glint-agent/src/tools.rs` | 2,124 | 内置工具定义与调度集中 |
| `crates/glint-agent/src/external_agent_ui.rs` | 2,109 | 外部 Agent 配置 UI 与 CLI 安装/检测逻辑混写 |

### 1.3 关键结构性债务

- **上帝结构体膨胀**：`AgentWorkspace`（`crates/glint-agent/src/lib.rs`）包含 **81 个字段**，`impl AgentWorkspace` 横跨 **50 个文件**，任何子页面状态变更都会触发大面积重渲染与借用冲突。
- **高频 UI 模式重复实现**：
  - `Icon::disclosure` 折叠区块散落在 **26 个文件**。
  - `notice: Option<...>` 提示条散落在 **14 个文件**，多数为文档流内渲染，出现/消失时会引发页面抖动。
  - `confirm_delete` / `confirming_remove` 二次确认逻辑在 **6 个文件**中各自手写。
  - `IconButton::render`（`src/components/icon.rs:577`）仅基于 `self.label` 哈希生成 GPUI 元素 ID，列表场景下多个同行按钮极易产生 ID 碰撞导致点击无响应。
- **Crate 边界过渡态未收尾**：`glint-agent` 中保留了 4 个指向 `glint-ide` 的薄转发 shim（`lsp.rs`、`project_files.rs`、`symbol_definition.rs`、`workbench_settings.rs`），且 `project_actions.rs` 与 `terminal_ui.rs` 仍停留在 `glint-agent`。
- **测试基线受损**：`cargo check -p glint-agent --tests` 存在 **29 处既有编译错误**（位于 `edits_ui.rs`、`file_preview.rs`、`panel_repositories.rs`），原因是跨 crate 引用了受 `#[cfg(test)]` 限制的 `glint-ide::workspace_diff::tests` 与 `glint-ide::merge_conflicts::tests`。

## 2. 值得单独抽取的公共 UI 组件（`src/components/`）

### 2.1 `IconButton` 显式 ID 支持（修复碰撞根因）

- **现状问题**：`src/components/icon.rs:577` 仅使用 `self.label` 计算 element ID，列表中多行复用相同文案（如“编辑”“删除”）时，GPUI 事件命中会被后渲染元素覆盖。
- **改造方案**：为 `IconButton` 增加可选 `.id(impl Into<ElementId>)` builder 方法；保留 `label` 作为兜底，同时在列表/菜单场景强制传入带行键的唯一 ID。

### 2.2 `NoticeToast` 悬浮提示组件

- **现状问题**：14 个文件各自维护 `notice: Option<...>` 并在页面顶部流内渲染，出现或关闭时推动下方布局抖动。`workflow_ui.rs` 已验证右下角悬浮 Toast（普通消息 4 秒自动消失、错误消息常驻可手动关闭）的零抖动方案。
- **改造方案**：将 `workflow_ui.rs` 的浮层 Toast 抽象为 `src/components/toast.rs`（或 `notice_toast.rs`），统一 `ToastLevel`（Info / Success / Warning / Error）、自动消失计时与覆盖层定位，逐步替换 14 处流内 Banner。

### 2.3 `InlineConfirm` 行内二次确认组件

- **现状问题**：6 个文件（含 `terminal_ui.rs` 快捷指令菜单）分别维护 `confirm_delete: Option<...>` 状态与确认/取消按钮样式，交互细节不统一。
- **改造方案**：在 `src/components/` 抽取轻量的 `InlineConfirm` 组件，封装“触发态（hover 显示图标） → 确认态（确认删除 / 取消）”的统一视觉与按钮 ID 隔离，支持行内紧凑布局。

### 2.4 `CollapsibleSection` 折叠区块组件

- **现状问题**：26 个文件重复编写 `Icon::disclosure` 旋转、标题栏 hover 态、计数徽章与展开内容缩进。
- **改造方案**：在 `src/components/` 抽取 `CollapsibleSection`，统一受控展开态、标题、右侧附加操作区（trailing actions）与折叠图标动效，消除大段样板渲染代码。

## 3. 职责不再单一、值得迁移与拆分的代码

### 3.1 拆解 `AgentWorkspace` 上帝对象

优先将与核心聊天主链路弱耦合、拥有独立状态机的整页视图拆为独立 GPUI `Entity<...>`，让 `AgentWorkspace` 退化为壳层协调者与共享上下文持有者：

1. **`WorkflowView`**：从 `crates/glint-agent/src/workflow_ui.rs`（2,376 行）抽离独立视图实体，仅通过回调/事件与 `AgentWorkspace` 交互，并补齐核心序列化与状态切换单元测试。
2. **`ExternalAgentSettingsView` + `external_agent/installer.rs`**：将 `external_agent_ui.rs`（2,109 行）中的包管理器检测（Bun/npm）、Windows 特殊策略与 CLI 安装执行逻辑下沉至纯业务模块 `external_agent/installer.rs`，UI 层只保留配置渲染与异步状态订阅。
3. **`ProviderSettingsView`**：将 `provider_ui.rs`（4,184 行）独立为子视图实体，降低 `AgentWorkspace` 字段数量与重渲染半径。

### 3.2 理顺 `glint-agent` 与 `glint-ide` 的职责边界

- **清理过渡 shim**：将 `glint-agent` 中 4 个薄转发文件（`lsp.rs`、`project_files.rs`、`symbol_definition.rs`、`workbench_settings.rs`）的调用方改为直接依赖 `glint-ide`，随后移除转发层。
- **迁移项目级工具**：`project_actions.rs`（项目/全局快捷指令配置）与 `terminal_ui.rs`（集成终端面板）本质属于 IDE 工作台能力，建议迁移至 `glint-ide`，由 `glint-agent` 通过 trait/桥接接口按需调用。

### 3.3 超大单文件按子模块目录拆分

对超过 4,000 行的单文件按“状态/数据模型 + 布局/算法 + 渲染 + 交互/事件 + 测试”拆分为同名目录（`mod.rs` 聚合导出，保持对外 API 兼容）：

- `src/components/code_card.rs`（9,909 行）→ `src/components/code_card/{mod,highlight,selection,layout,render}.rs`
- `src/components/document.rs`（8,882 行）→ `src/components/document/{mod,model,layout,selection,render}.rs`
- `crates/glint-agent/src/edits_ui.rs`（6,185 行）→ `crates/glint-agent/src/edits_ui/{mod,state,diff_view,actions}.rs`
- `crates/glint-mdeditor/src/workspace.rs`（4,434 行）→ `crates/glint-mdeditor/src/workspace/{mod,toolbar,outline,preview,editor}.rs`
- `crates/glint-agent/src/provider.rs`（4,336 行）→ `crates/glint-agent/src/provider/{mod,types,openai,anthropic,compat,...}.rs`
- `crates/glint-db/src/lib.rs`（2,756 行）→ `crates/glint-db/src/{lib,migrations,sessions,workflows,...}.rs`

## 4. 分阶段重构 Roadmap & TodoList

### Phase 0（P0）：止血与基础设施（高收益、低风险）

> 目标：修复测试编译基线、根除按钮 ID 碰撞隐患、沉淀最高频的 3 个公共 UI 组件。

- [x] **P0-1 修复 `glint-agent --tests` 29 处编译错误**
  - **涉及文件**：`crates/glint-ide/src/workspace_diff.rs`、`crates/glint-ide/src/merge_conflicts.rs`、`crates/glint-agent/src/edits_ui.rs`、`crates/glint-agent/src/file_preview.rs`、`crates/glint-agent/src/panel_repositories.rs`
  - **动作**：将跨 crate 测试辅助函数改为通过 `test-utils` feature 暴露（或迁移对应单测至 `glint-ide`），解除对 `#[cfg(test)]` 私有模块的跨 crate 引用。
  - **验收**：`cargo check -p glint-agent --tests` 零报错通过。
- [x] **P0-2 为 `IconButton` 增加显式 `.id(...)` 接口**
  - **涉及文件**：`src/components/icon.rs` 及列表内复用 `IconButton` 的调用点
  - **动作**：支持传入显式 `ElementId`，排查 `terminal_ui.rs`、`workflow_ui.rs` 等列表操作区，消除同 label 碰撞。
  - **验收**：`cargo check -p gpui-glint --lib` 通过；列表中多行编辑/删除按钮点击互不干扰。
- [x] **P0-3 抽取公共 `NoticeToast` 浮层提示组件**
  - **涉及文件**：新建 `src/components/notice_toast.rs`（导出至 `src/components/mod.rs`）；已迁移 `workflow_ui.rs`，其余页面可按需逐步替换 `notice: Option<...>`
  - **动作**：统一浮层定位、定时自动消失（Info 4s / Error 常驻）与关闭按钮，彻底消除顶部提示抖动。
  - **验收**：`workflow_ui.rs` 与首批迁移页面在触发提示时零布局偏移。
- [x] **P0-4 抽取公共 `InlineConfirm` 二次确认组件**
  - **涉及文件**：新建 `src/components/inline_confirm.rs`；已迁移 `project_actions.rs`、`external_agent_ui.rs`、`mcp_ui.rs`
  - **动作**：统一 hover 显隐图标 + 行内二次确认交互，内建唯一元素 ID。
  - **验收**：核心删除/移除操作切换至 `InlineConfirm`，代码无重复样板。
- [x] **P0-5 抽取公共 `CollapsibleSection` 折叠面板组件**
  - **涉及文件**：新建 `src/components/collapsible.rs`；已落地 `external_agent_ui.rs`、`mcp_ui.rs`，后续可逐步覆盖其余 `Icon::disclosure` 场景
  - **动作**：统一折叠图标、标题栏样式与右侧操作槽位。
  - **验收**：核心面板完成替换，折叠视觉与键盘/鼠标交互一致。

### Phase 1（P1）：拆解 `AgentWorkspace` 与业务/UI 分层

> 目标：显著削减 `AgentWorkspace` 字段与 `impl` 文件数量，将独立页面和纯业务逻辑抽离。

- [x] **P1-1 将 `external_agent_ui.rs` 中的安装与检测逻辑下沉至 `external_agent/installer.rs`**
  - **涉及文件**：`crates/glint-agent/src/external_agent_ui/`、`crates/glint-agent/src/external_agent/installer.rs`
  - **动作**：迁移 `PackageManager` 探测、`run_package_global_install`、`run_bun_install` 与 Windows 特殊策略，补齐单元测试。
  - **验收**：UI 文件仅负责渲染与异步任务触发；`cargo check -p glint-agent --tests` 通过。
- [x] **P1-2 模块化拆解 `workflow_ui.rs` 并补齐单元测试**
  - **涉及文件**：`crates/glint-agent/src/workflow_ui/{mod,actions,render,tests}.rs`
  - **动作**：按状态模型、业务动作、页面渲染与单测拆分模块，打破 0 单测现状。（注：将页面进一步抽离为独立 GPUI `Entity<WorkflowView>` 可作为后续独立迭代推进）
  - **验收**：`cargo check -p glint-agent --tests` 通过。
- [x] **P1-3 模块化拆解 `external_agent_ui.rs`**
  - **涉及文件**：`crates/glint-agent/src/external_agent_ui/{mod,actions,render,tests}.rs`
  - **动作**：拆分配置状态、异步动作、页面渲染与单测，与 `external_agent/installer.rs` 解耦。
  - **验收**：外部 Agent 配置页编译与测试通过。
- [x] **P1-4 模块化拆解 `provider_ui.rs`**
  - **涉及文件**：`crates/glint-agent/src/provider_ui/{mod,actions,render,tests}.rs`
  - **动作**：将 4,184 行大文件拆分为状态定义、动作逻辑、渲染层与单测四个子模块。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 通过。

### Phase 2（P2）：Crate 边界收敛与超大单文件模块化

> 目标：完成 `glint-agent` → `glint-ide` 架构收口，将 4,000+ 行巨型单文件拆分为清晰的子模块目录。

- [x] **P2-1 清理 `glint-agent` 中 `glint-ide` 转发 shim**
  - **涉及文件**：删除 `crates/glint-agent/src/{lsp,symbol_definition,workbench_settings}.rs`，清理 `project_files.rs` 冗余重导出，引用方直接指向 `glint_ide::settings::*`
  - **动作**：外部直接引入 `glint_ide::*`，删除薄转发层（`project_files.rs` 仅保留 `bridge_adapter` 适配层）。
  - **验收**：全 workspace 编译通过，无多余 re-export 胶水文件。
- [x] **P2-2 将 `project_actions` 领域模型、持久化与 Makefile 发现迁移至 `glint-ide`**
  - **涉及文件**：新建 `crates/glint-ide/src/project_actions.rs`、精简 `crates/glint-agent/src/project_actions.rs`
  - **动作**：迁移 `Action`、`ActionScope`、`Config`、`load_config`、`save_config`、`make_actions`、`discover`、`action_command` 至 `glint-ide` 并补齐单测。（注：`terminal_ui.rs` 强依赖 `alacritty_terminal` 与 `AgentWorkspace` 侧栏状态，保留在 `glint-agent` 作为后续专项迁移）
  - **验收**：`cargo test -p glint-ide --lib project_actions::tests` 2/2 通过，`cargo check --workspace --lib` 通过。
- [x] **P2-3 拆分核心渲染组件目录（`code_card.rs`、`document.rs`、`composer.rs`）**
  - **涉及文件**：`src/components/code_card/{mod,highlight,layout,render,tests}.rs`、`src/components/document/{mod,actions,render,tests}.rs`、`src/components/composer/{mod,render,tests}.rs`
  - **动作**：按职责拆分为目录模块，保持 `pub use` 对外签名不变。
  - **验收**：`cargo check -p gpui-glint --tests` 0 报错、0 警告通过。
- [x] **P2-4 拆分业务大文件（`edits_ui.rs`、`provider.rs`、`glint-mdeditor/workspace.rs`、`glint-db/lib.rs`）**
  - **涉及文件**：`crates/glint-agent/src/edits_ui/{mod,file_diff,tests}.rs`、`crates/glint-agent/src/provider/{mod,transport,tool_recovery,tests}.rs`、`crates/glint-mdeditor/src/workspace/{mod,render,tests}.rs`、`crates/glint-db/src/{lib,render,tests}.rs`
  - **动作**：按子领域与渲染/测试层拆分模块。
  - **验收**：`cargo check --workspace --lib`、`cargo check -p glint-mdeditor --tests`、`cargo check -p glint-db --tests`、`cargo check -p glint-agent --tests` 全部通过。

### Phase 3（P3）：深度解耦专项

> 目标：将独立页面真正抽离为独立 GPUI `Entity<View>`（零 `impl AgentWorkspace` 耦合），并按 PTY/视图/宿主集成边界拆解超大子系统。

- [x] **P3-1 将 `WorkflowView` 抽离为独立 GPUI `Entity<WorkflowView>`**
  - **涉及文件**：`crates/glint-agent/src/workflow_ui/{mod,actions,render}.rs`、`crates/glint-agent/src/lib.rs`、`crates/glint-agent/src/hosting.rs`
  - **动作**：将 `workflow_ui::State` 升级为实现 `gpui::Render` 与 `gpui::EventEmitter<WorkflowViewEvent>` 的独立 `WorkflowView`，移除 `workflow_ui/` 中全部 `impl AgentWorkspace` 耦合；宿主通过 `Entity<WorkflowView>` + `cx.subscribe` / `cx.observe` 注入执行上下文（`provider` / `thinking` / `access`）与当前项目路径。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-2 按层次模块化拆解 `terminal_ui.rs`（3,888 行 → 6 文件）**
  - **涉及文件**：`crates/glint-agent/src/terminal_ui/{mod,session,view,render,workspace,tests}.rs`
  - **动作**：拆分状态/事件定义（`mod.rs`）、PTY/alacritty `Session` 与输出链接解析（`session.rs`）、`TerminalView` 交互与绘制逻辑（`view.rs`）、`Render` + `EntityInputHandler`（`render.rs`）、`AgentWorkspace` 面板集成（`workspace.rs`）及单测（`tests.rs`），为后续跨 crate 下沉或独立终端容器扫清边界障碍。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-3 将 `ExternalAgentView` 抽离为独立 GPUI `Entity<ExternalAgentView>`**
  - **涉及文件**：`crates/glint-agent/src/external_agent_ui/{mod,actions,render}.rs`、`crates/glint-agent/src/provider_ui/{mod,actions,render}.rs`、`crates/glint-agent/src/lib.rs`、`crates/glint-agent/src/hosting.rs`、`crates/glint-agent/src/partner_model.rs`、`crates/glint-agent/src/system_feed.rs`
  - **动作**：将 `external_agent_ui::State` 升级为实现 `gpui::Render` 与 `gpui::EventEmitter<ExternalAgentViewEvent>` 的独立 `ExternalAgentView`，移除 `external_agent_ui/` 中全部 `impl AgentWorkspace` 耦合；提取无状态 `settings_page_container` 供设置子页复用；宿主通过 `cx.subscribe` 响应 `CatalogChanged` / `ModelsCached` 事件并统一从单一数据源读取目录。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-4 拆解 `crates/glint-agent/src/lib.rs`（5,092 行 → 1,718 行，-66%）**
  - **涉及文件**：`crates/glint-agent/src/lib.rs`、新建 `session_dispatch.rs`（1,034 行）、`workspace_chrome.rs`（1,025 行）、`conversation_view.rs`（1,143 行）、`composer_chips.rs`（196 行）
  - **动作**：按职责分离会话生命周期与请求调度（`session_dispatch.rs`）、窗口顶栏/导航轨/侧栏/状态栏与根 `Render`（`workspace_chrome.rs`）、消息流/大纲/图片预览/欢迎页（`conversation_view.rs`）及输入框芯片纯函数（`composer_chips.rs`）。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-5 将 `McpView` 抽离为独立 GPUI `Entity<McpView>`**
  - **涉及文件**：`crates/glint-agent/src/mcp_ui.rs`、`crates/glint-agent/src/provider_ui/render.rs`、`crates/glint-agent/src/lib.rs`、`crates/glint-agent/src/hosting.rs`
  - **动作**：将 `mcp_ui::State` 升级为实现 `gpui::Render` 的独立 `McpView`，彻底移除 `mcp_ui.rs` 中全部 `impl AgentWorkspace` 耦合，复用 `settings_page_container`。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-6 将 `MemoryView` 抽离为独立 GPUI `Entity<MemoryView>`**
  - **涉及文件**：`crates/glint-agent/src/memory_ui.rs`、`crates/glint-agent/src/provider_ui/render.rs`、`crates/glint-agent/src/lib.rs`、`crates/glint-agent/src/hosting.rs`、`crates/glint-agent/src/session_dispatch.rs`
  - **动作**：将 `memory_ui::State` 升级为实现 `gpui::Render` 与 `gpui::EventEmitter<MemoryViewEvent>` 的独立 `MemoryView`，内聚记忆正文 `DocumentEditor` 预览缓存，通过 `RunArchiveNow` / `CancelRecall` 事件与宿主后台整理调度解耦。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错、0 新增警告通过。
- [x] **P3-7 将 `SkillsView` 抽离为独立 GPUI `Entity<SkillsView>` 并分离 `@` 上下文补全**
  - **涉及文件**：`crates/glint-agent/src/skills_ui/{mod,context,tests}.rs`（删除原 `skills_ui.rs`）、`crates/glint-agent/src/lib.rs`、`crates/glint-agent/src/hosting.rs`、`crates/glint-agent/src/provider_ui/render.rs`
  - **动作**：将设置页 `SkillsView` 抽离为实现 `gpui::Render` 与 `gpui::EventEmitter<SkillsViewEvent>` 的独立实体（内聚 `DocumentEditor` 预览缓存），并将输入框 `@` 技能上下文同步（`sync_skill_context` / `reset_skill_context` / `select_skill_context`）隔离在 `skills_ui/context.rs`，通过订阅 `CatalogReloaded` 事件联动刷新。
  - **验收**：`cargo check --workspace --lib` 与 `cargo check -p glint-agent --tests` 0 报错通过。
- [x] **P3-8 清零 `glint-ide` 既有编译警告（全 workspace `--lib` 0 警告达标）**
  - **涉及文件**：`crates/glint-ide/src/workspace.rs`、`crates/glint-ide/src/workspace/search_panel.rs`
  - **动作**：清理 `workspace.rs` 中 10 处未使用的导入，并修正 `SearchPanelState` 与 `SearchRow` 的 `pub(crate)` 可见性以消除 `private_interfaces` 警告。
  - **验收**：`cargo check --workspace --lib` 0 报错、0 警告通过。
- [x] **P3-9 按模块拆解 `app_tools_ui.rs`（6,416 行）与 `glint-ide/src/workspace.rs`（3,673 行 → 730 行）**
  - **涉及文件**：`crates/glint-agent/src/app_tools_ui/{mod,presentation,tool_panel,transcript,interactions,tests}.rs`（删除原 `app_tools_ui.rs`）、`crates/glint-ide/src/workspace.rs`、`crates/glint-ide/src/workspace/{git_changes,editor_nav,render}.rs`
  - **动作**：将 `app_tools_ui.rs` 拆分为核心事件订阅/缓存、纯展示与 Todo 分组函数、工具面板渲染、消息流/Markdown 预览、提问与审批交互及测试 6 个子模块（非测试文件均控制在 1,500 行以内）；将 `glint-ide/src/workspace.rs` 中 Git 变更与 Diff/冲突、文件导航与设置、`impl Render` 分别抽离至 `workspace/{git_changes,editor_nav,render}.rs`，主文件缩减 80%。
  - **验收**：`cargo check --workspace --lib` 0 报错、0 警告通过；`cargo check -p glint-agent --tests` 0 报错通过。
- [x] **P3-10 按模块拆解剩余全部 3,000+ 行大文件（5 个文件共 18,782 行）**
  - **涉及文件**：
    - `crates/glint-api/src/plugins/{mod,specs,header_actions,worker,tests}.rs`（原 `plugins.rs` 4,293 行）
    - `src/components/file_preview/{mod,tree,render,tests}.rs`（原 `file_preview.rs` 4,162 行）
    - `src/components/diff_card/{mod,selection,render,tests,bridge}.rs`（原 `diff_card.rs` 3,638 行）
    - `crates/glint-agent/src/external_agent/acp/{mod,transport,updates,tests}.rs`（原 `acp.rs` 3,427 行）
    - `src/components/git_graph/{mod,render,horizontal,tests}.rs`（原 `git_graph.rs` 3,262 行）
  - **动作**：按协议/规范、运行期/传输、选区/目录树/渲染与测试拆分模块目录，保持全部对外 `pub` API 与 `include_str!` 路径兼容。
  - **验收**：`cargo check --workspace --lib`、`cargo check -p gpui-glint --tests`、`cargo check -p glint-api --tests` 均 **0 报错、0 警告**；`cargo check -p glint-agent --tests` **0 报错**。
- [ ] **P3-11 后续可选专项**：按模块拆解剩余 2,000+ 行文件（`plugin_ui.rs`、`projects_page.rs`、`environment_ui.rs`、`prompt_editor.rs`、`table.rs`、`tools.rs`），或将 `schedule_ui` / `channels` / `provider_ui` 进一步抽离为独立 `Entity<View>`。

## 5. 执行约定与验证基线

1. **小步提交、结构与功能分离**：每个 Todo 项单独成 PR / Commit；纯搬迁与纯拆分不夹带行为变更，降低排查成本。
2. **统一编译检查命令**：
   - 组件库检查：`cargo check -p gpui-glint --lib`
   - Agent 检查：`cargo check -p glint-agent --lib`
   - 完成 P0-1 后启用测试检查：`cargo check -p glint-agent --tests` 与 `cargo test -p glint-agent`
3. **新增单文件红线建议**：后续新增或重构出的业务文件尽量控制在 **1,500 行以内**；任何具备独立状态机的完整页面，不再向 `AgentWorkspace` 挂接新字段。
