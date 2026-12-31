# Glint 开发工具平台架构全景

[实施路线图](glint-platform-roadmap.md) · [现有代码与接入指南](#当前实现) · [工程分层规范](architecture.md)

**目标体验**　在同一个工作区中，从项目树打开源码，在右侧对照 HTTP 请求，在底部运行终端，从响应头跳转浏览器。切换焦点时快捷键跟随当前工具，重新打开工作区后恢复布局和草稿。新增一种工具时，开发者只需提供资源打开器、视图、命令和服务，复用现有窗口与布局能力。

**当前进度**　`glint-platform-arch` 已接入静态导航注册、命令注册（含撤销）、双栏状态、Web 宿主状态同步与独立工作台核心 `glint-workbench-core`（窗口级懒挂载与注销，零业务包依赖）。应用装配与窄服务工厂已独立到 `application/`，Markdown 支持按需编译。装配入口仍直接依赖内置模块。路由和文档已共用导航与渲染入口。内置模块按编译特性贡献命令和工具窗口。完整编辑器接入、布局恢复和远程工作区仍待推进。下文的 Rust 片段均为接口草案，现有实现见[当前实现](#当前实现)与[路线图中的源码索引](glint-platform-roadmap.md)。

## 一、整体架构

采用微内核思路组织模块化单体。内置功能以 Rust crate 静态装配，统一窗口、命令和资源契约。布局参考 JetBrains 的工具窗口，视图使用 Zed 风格的 GPUI Entity，模块通过声明扩展点接入。

下图表示**运行时协作关系**。注册表按功能查找贡献，功能通过平台契约访问公共能力。为便于阅读，图中选取六类开发工具，Agent、Markdown、需求、审查和应用管理遵循相同约定。

```mermaid
flowchart TD
    A[Glint Application] --> W[Glint Workbench]
    W --> R[Feature Registry]
    W --> P[Platform]
    R --> API[API Client]
    R --> Web[Browser]
    R --> DB[Database]
    R --> T[Terminal]
    R --> Git[Git]
    R --> E[Editor]
    API --> P
    Web --> P
    DB --> P
    T --> P
    Git --> P
    E --> P
    P --> F[Foundation]
    P --> U[GPUI Glint]
    U --> G[GPUI]
```

### 核心目标与判断标准

| 目标 | 验证方式 |
| --- | --- |
| Workbench 只处理通用交互 | 新增示例工具时，工作台核心没有新增业务枚举、字段或分支 |
| 模块可独立开发、测试、按需编译 | 分别构建完整发行版和关闭一个可选模块的精简版，两者能读取同一份旧布局 |
| 所有工具共享窗口、布局、Tab、主题和快捷键 | 在同一 Pane 混排文件、请求和 SQL，切换焦点后只触发当前工具的动作 |
| 新功能通过注册接入 | 由同一份贡献生成入口、命令检索结果、资源打开与恢复逻辑 |
| 保留第三方扩展能力 | 外部扩展使用版本化协议，越权调用被拒绝，扩展退出后宿主仍能工作 |

**范围边界**　优先迁移现有功能和持久化数据。应用继续使用 Rust、GPUI 和现有打包入口。首个可用版本以 Markdown 与 API 在同一工作区协作为验收场景。第三方市场、完整调试器和多种远程后端分别立项，不阻塞首版。

## 二、推荐项目目录

下列目录表达最终职责。带“规划”的边界先在现有 crate 内作为模块实现，出现独立复用、测试或编译隔离需求后再拆包。名称沿用当前仓库，避免与已有 `glint-app` 冲突。

```text
gpui-glint/
├── Cargo.toml
├── src/                           gpui-glint 通用 UI 组件库
│   ├── components/                 组件与图标
│   ├── theme/                      主题与设计令牌
│   ├── paths.rs                    路径展示
│   └── process.rs                  跨平台进程辅助
├── crates/
│   ├── glint/                      规划，应用入口与内置模块装配
│   ├── glint-core/                 规划，资源标识与通用值类型
│   ├── glint-platform/             平台契约、注册表、布局模型
│   ├── glint-workbench-core/       独立工作台核心，窗口级视图所有权与工厂（无业务依赖）
│   ├── glint-workbench/            当前二进制与装配入口，逐步向核心收敛
│   ├── glint-workspace/            规划，工作区模型与生命周期
│   ├── glint-runtime/              运行时、日志、代理、SQLite 基础能力
│   ├── glint-settings/             规划，分层配置与设置贡献
│   ├── glint-storage/              规划，版本迁移与持久化接口
│   ├── glint-keymap/               规划，按键映射与冲突诊断
│   ├── glint-command/              规划，先复用 glint-platform/command
│   ├── glint-api/                  API 调试与请求集合
│   ├── glint-http/                 无 UI 的 HTTP 执行引擎（零 GPUI 依赖）
│   ├── glint-script/               规划，脚本运行与资源限制
│   ├── glint-web/                  浏览器与原生 WebView
│   ├── glint-db/                   数据库与查询
│   ├── glint-ide/                  项目文件、语言服务、Git 与编辑能力
│   ├── glint-terminal/             规划，从 Agent 中提取终端能力
│   ├── glint-git/                  规划，按需从 IDE 提取 Git 服务
│   ├── glint-editor/               规划，按需从 IDE 提取编辑器
│   ├── glint-agent/                Agent 会话、项目协作与工作流
│   ├── glint-mdeditor/             Markdown 编辑与预览
│   ├── glint-req/                  需求管理
│   ├── glint-review/               代码审查
│   ├── glint-app/                  应用与开发工具管理
│   ├── glint-vault/                凭据管理
│   ├── glint-plugin/               现有插件契约
│   ├── glint-plugin-host/          插件加载与生命周期
│   ├── glint-plugin-registry/      插件注册与分发模型
│   ├── glint-plugin-cli/           插件命令行
│   └── glint-plugin-server/        插件服务
├── docs/                           架构、接入与迁移记录
├── packaging/                      各平台打包入口
└── xtask/                          架构检查与工程任务
```

原方案中的 `glint-database` 对应现有 `glint-db`。`glint-extension` 的职责优先由现有插件系列 crate 承担。`Foundation` 指共享基础类型和运行时能力，可由多个包实现。

## 三、目标编译依赖与职责

箭头表示 Cargo 直接依赖。装配入口同时认识宿主和内置功能。工作台核心只认识契约。注册表保存外部传入的工厂，运行时调用工厂无需平台反向依赖实现。

```mermaid
flowchart TD
    A[glint 装配入口] --> W[glint-workbench 核心]
    A --> API[glint-api]
    A --> Web[glint-web]
    A --> Other[其他内置模块]
    W --> P[glint-platform]
    API --> P
    Web --> P
    Other --> P
    API --> H[glint-http]
    P --> UI[gpui-glint]
    P --> C[glint-core]
    H --> C
    H --> R[glint-runtime]
```

| 边界 | 持有的数据与行为 | 约束 |
| --- | --- | --- |
| Application | 发行版功能列表、依赖组装、全局初始化、退出 | 允许引用具体模块，保持现有可执行文件名 |
| Workbench | 每窗口焦点、Pane、Dock、弹窗、状态栏、导航 | 不解析 HTTP 草稿、SQL 或插件业务数据 |
| Platform | 描述符、命令、打开器、视图工厂、宿主事件 | UI 契约可用 GPUI，禁止引用业务 crate |
| Feature | 领域视图、编辑草稿、局部任务、业务用例 | 子实体只接收状态、上报事件，禁止在 render 中回读宿主 |
| Domain / Runtime | 数据模型、协议、存储、执行引擎 | 无 GPUI 依赖，可用普通 Rust 测试 |
| UI Kit | 通用控件、主题、图标和交互原语 | 禁止业务类型和平台反向依赖 |

跨功能优先使用资源打开、命令或窄服务接口。例如审查模块发出“打开文件并定位行号”，编辑器负责解析、选区与滚动。需要同步返回数据时注入类型化服务，避免全局事件总线承担请求响应。共享状态只有一个权威持有者。

## 四、模块注册与启动

当前 [FeatureDescriptor 与 FeatureRegistry](../crates/glint-platform/src/lib.rs) 收集导航页，[ModuleDescriptor](../crates/glint-workbench/src/application.rs) 负责注册与挂载。下一步将页面、Item、工具窗口、命令、资源打开器、设置与服务描述统一装配。注册阶段只收集元数据与工厂，首次使用时再建立重型实体、连接和进程。

```rust
// 目标接口草案，统一处理重复 ID、缺失依赖和不支持的版本。
pub trait Feature {
    fn id(&self) -> &'static str;
    fn register(&self, registry: &mut Contributions) -> Result<(), RegistrationError>;
}

impl Feature for ApiFeature {
    fn id(&self) -> &'static str { "glint.api" }

    fn register(&self, r: &mut Contributions) -> Result<(), RegistrationError> {
        r.tool_window::<CollectionPanel>("api.collections", DockSide::Left)?;
        r.tool_window::<HistoryPanel>("api.history", DockSide::Left)?;
        r.item::<RequestItem>("api.request")?;
        r.opener::<ApiRequestOpener>("glint://api")?;
        r.command::<SendRequest>("api.sendRequest")?;
        r.settings::<ApiSettings>("api")?;
        Ok(())
    }
}
```

```mermaid
sequenceDiagram
    participant App as 应用入口
    participant F as 内置模块
    participant R as 注册表
    participant W as 工作台
    App->>F: 按发行配置收集贡献
    F->>R: 声明 ID、工厂和能力
    App->>R: 校验并冻结
    R-->>App: 返回有效注册表或冲突明细
    App->>W: 注入注册表和工作区服务
    W->>R: 解析旧布局与首个资源
    R-->>W: 返回匹配工厂
    W->>W: 挂载可见视图并恢复焦点
```

内置模块冲突在启动检查和 CI 中报告双方 ID。外部贡献先在临时集合校验，通过后整体发布。禁用扩展时撤销命令和订阅，已打开的脏文档先走关闭协商。所有持久化 ID 与显示文案分离。

## 五、Workbench 窗口与布局

一个应用可打开多个窗口，每个窗口有一个 Workbench 实例。工作区提供资源和共享服务，窗口独立保存布局与焦点。左右和底部工具区共享 Dock 模型，中央区域允许异构 Tab。

```mermaid
flowchart TD
    W[Workbench] --> Top[TitleBar]
    W --> L[WorkspaceLayout]
    W --> Status[StatusBar]
    L --> Left[Left Dock]
    L --> Center[PaneGroup]
    L --> Right[Right Dock]
    L --> Bottom[Bottom Dock]
    Left --> Project[Project / Collections]
    Right --> Assist[Database / Agent]
    Bottom --> Terminal[Terminal / Git / Problems]
    Center --> A[Pane A]
    Center --> B[Pane B]
    A --> A1[文件与 HTTP 请求 Tab]
    B --> B1[网页与 SQL 查询 Tab]
```

宿主只持有布局根、焦点、工作区句柄和注册表。模块决定自己如何渲染正文与工具栏。窗口关闭前按资源合并保存提示，取消时保留原窗口和任务。

## 六、Item、Pane、PaneGroup、Dock 与 ToolWindow

| 抽象 | 标识和所有权 | 典型操作 |
| --- | --- | --- |
| Resource | `ResourceId` 指向工作区中的逻辑资源 | 解析、加载、保存、定位 |
| Item | `ItemId` 指向一次打开的视图 | 激活、编辑、保存、关闭、快照 |
| Pane | 持有有序 Item 列表与活动 ItemId | 固定、排序、关闭、拖拽、最近访问 |
| PaneGroup | 递归分割树的根 | 左右或上下分屏、交换、调节比例、合并空栏 |
| ToolWindow | 由功能注册并按窗口实例化 | 展开、折叠、移动、恢复焦点 |
| Dock | 记录停靠位置、尺寸、可见性和激活工具 | 挂载工具、切换、恢复 |

```rust
// Item 的具体实现持有 Entity<T>。宿主只保存经过类型擦除的句柄。
pub trait ItemHandle {
    fn id(&self) -> ItemId;
    fn resource(&self) -> Option<&ResourceId>;
    fn view(&self) -> AnyView;
    fn title(&self, cx: &App) -> SharedString;
    fn is_dirty(&self, cx: &App) -> bool;
    fn save(&self, cx: &mut App) -> Task<Result<(), SaveError>>;
    fn prepare_close(&self, cx: &mut App) -> Task<CloseDecision>;
    fn snapshot(&self, cx: &App) -> Option<ItemSnapshot>;
}

pub struct Pane {
    items: Vec<Box<dyn ItemHandle>>,
    active: Option<ItemId>,
}

pub enum PaneNode {
    Leaf(Entity<Pane>),
    Split {
        axis: Axis,
        ratio: f32,
        first: Box<PaneNode>,
        second: Box<PaneNode>,
    },
}
```

移动 Tab 保留 `ItemId`。显式“在另一栏打开”创建新视图并共享文档模型，选区和滚动独立。关闭最后一个脏视图时提供保存、放弃和取消。保存失败保留视图。分屏变化后焦点回到原活动项，空叶子合并，根节点至少保留一个 Pane。

| 默认停靠 | 工具 | 迁移约束 |
| --- | --- | --- |
| 左侧 | 项目树、集合、历史、Git | Sidebar 通过 observe 更新，业务状态由对应 View 持有 |
| 右侧 | 数据库对象、AI 助手 | 可移动，隐藏不丢失会话 |
| 底部 | 终端、问题、调试、Git 日志 | 隐藏与终止进程分离，关闭时确认运行中任务 |

左右排列使用 `ResizableDivider::horizontal`，上下排列使用 `ResizableDivider::vertical`。圆角面板用 RoundedCard 或匹配的遮罩。原生 WebView 采用独立弹窗或遮挡同步，不能依赖 GPUI 图层覆盖原生子窗口。

## 七、glint-api 如何接入平台

[ApiView](../crates/glint-api/src/api_ui.rs) 目前承接原 API 工作台的协调职责，旧名 `Workbench` 仍可导入。改名没有消除其内部协调逻辑。目标是让独立运行入口与综合工作台使用同一组贡献，按功能逐项移出根实体。

| 当前能力 | 目标贡献 | 状态与服务归属 |
| --- | --- | --- |
| 请求编辑、响应、轨迹 | RequestItem，内部组合 RequestConfigView 和 ResponsePanel | 草稿归请求模型，滚动与搜索归视图，调用归执行服务 |
| 集合与历史 | CollectionPanel、HistoryPanel | 工作区仓库管理列表，双击发出打开资源事件 |
| 环境与代理 | EnvironmentItem、ProxyItem | 环境选择归工作区，代理服务显式启停 |
| Curl 导入 | CurlImportDialog 与 `api.importCurl` | 导入成功创建草稿并交给打开器 |
| 新请求、发送、取消 | `api.newRequest`、`api.sendRequest`、`api.cancelRequest` | 焦点决定请求目标，任务 ID 用于取消 |
| MCP 调用历史、共享密码箱、插件 | 注册工具或跳转已有共享页面 | 保留单一凭据来源与插件宿主 |

推荐在 `glint-api/src` 保留 `api_ui.rs` 和 `hosting.rs` 作为过渡适配，新增 `feature.rs` 声明贡献。`collection_ui/`、`request_config_ui/`、`response_ui/`、`environment_ui/`、`proxy_ui/` 与 `curl_ui.rs` 继续持有各自视图。分离 `request_execution.rs` 和 `http.rs` 的无 UI 执行部分，逐步缩减根实体字段与实现块。

```mermaid
sequenceDiagram
    participant C as CollectionPanel
    participant P as 资源打开器
    participant W as Workbench / Pane
    participant R as RequestItem
    C->>P: 打开工作区 demo 的请求 123
    P->>P: 校验工作区并解析 ResourceId
    P->>W: 传递资源与打开策略
    alt 已打开且允许复用
        W->>R: 激活已有视图
    else 新建或显式分屏
        W->>P: 请求已注册工厂
        P-->>W: 返回新 ItemHandle
        W->>R: 挂载并恢复焦点
    end
```

### 共享执行引擎

```mermaid
flowchart TD
    UI[RequestItem] --> Run[HTTP Engine]
    CLI[CLI / 自动化测试] --> Run
    MCP[MCP 工具] --> Run
    Run --> Resolve[变量解析与前置脚本]
    Resolve --> Plan[代理与连接配置]
    Plan --> HTTP[发送与重定向]
    HTTP --> Trace[分阶段轨迹]
    HTTP --> Post[响应处理与断言]
    Trace --> Result[ExecutionResult]
    Post --> Result
```

`RequestSpec` 描述方法、地址、头和请求体。`ExecutionContext` 注入工作区变量快照、凭据解析、代理、超时与取消。`ExecutionResult` 聚合响应、轨迹、断言和耗时。执行失败保留已采集轨迹。网络调用、脚本和重定向均受同一取消信号约束。敏感字段在写入历史或输出日志前脱敏。CLI 和 MCP 通过同一执行用例工作，不需要构造窗口。

## 八、资源标识与跨模块打开

统一入口为 `open_resource(uri, options)`。资源用稳定 ID，视图用独立实例 ID。位置、选中行和打开方式属于打开参数。注册表按协议与资源类型选择打开器，校验工作区、访问权限及资源存在性，随后决定复用、分屏或新建窗口。

| 示例 URI | 目标 | 默认行为 |
| --- | --- | --- |
| `file:///D:/workspace/demo/src/main.rs` | EditorItem | 复用当前工作区文档并跳转到指定行 |
| `glint://api/workspaces/demo/requests/123` | RequestItem | 激活已有请求，显式分屏时创建新视图 |
| `glint://api/workspaces/demo/environments/42` | EnvironmentItem | 进入环境编辑 |
| `glint://database/workspaces/demo/connections/7/tables/users` | TableItem | 解析连接引用，按需重新认证 |
| `glint://database/workspaces/demo/queries/9` | QueryItem | 恢复 SQL 草稿，不自动执行 |
| `glint://settings/editor` | SettingsItem | 激活当前窗口设置页 |
| `https://example.org/docs` | BrowserItem | 按浏览器会话策略打开 |

最近访问、前进后退、全局搜索、Deep Link 与 Agent 跳转复用相同入口。外部链接只能打开已注册且允许外部访问的资源。禁止把 URI 直接解释为命令、脚本或数据库操作。恢复缺失资源时保留可重试占位和关闭操作。

## 九、命令系统与快捷键

```mermaid
flowchart TD
    K[快捷键与 GPUI Action] --> C[Command Registry]
    M[菜单 / 按钮 / 命令面板] --> C
    A[Agent / MCP 允许的操作] --> C
    C --> F[解析焦点与工作区上下文]
    F --> Check[可用条件与权限检查]
    Check -->|允许| H[执行处理器]
    Check -->|需要确认| D[用户确认]
    D -->|同意| H
    Check -->|拒绝| X[返回原因]
    D -->|取消| X
```

命令描述包含稳定 ID、标题、关键词、作用域、可用条件与处理器。GPUI 原生 Action 和 KeyBinding 负责焦点分发。优先级为当前控件、活动 Item、窗口、应用。相同作用域冲突需要在注册或配置时报告。面板隐藏不可用命令或给出原因，执行端重新校验。当前命令面板使用的 `cmd:*` ID 迁移时保留别名。

| 焦点 | Ctrl + Enter 示例 | 其他命令示例 |
| --- | --- | --- |
| RequestItem | 发送当前请求 | `api.importCurl`、`api.newRequest` |
| QueryItem | 执行所选 SQL | `database.newQuery` |
| Terminal | 交给终端处理 | `terminal.new` |
| EditorItem | 由编辑器按键映射决定 | `editor.goToDefinition` |
| 窗口 | 无匹配时不触发业务操作 | `workbench.splitRight`、`workbench.closeActiveItem` |

## 十、工作区、存储与远程开发

Application 管理进程级服务，Window 管理一份可见布局，Workspace 表示能被一个或多个窗口使用的开发资源集合。例如，`demo` 工作区可以包含 `frontend` 和 `backend` 两个项目，共享 API 集合、开发环境和数据库连接引用。

| 生命周期 | 资源 | 释放时机 |
| --- | --- | --- |
| 应用 | 设置、主题、日志、进程级服务 | 应用退出，先阻止新任务 |
| 工作区 | 项目、连接池、索引、文件监听、共享文档 | 最后一个使用者离开，停止监听与工作区任务 |
| 窗口 | Pane 树、Dock、焦点历史、原生句柄 | 窗口关闭前完成视图移交 |
| Item | 编辑选择、局部任务、临时控件 | 关闭协商成功，取消任务并释放订阅 |

**恢复与切换顺序**　先预检目标工作区，再确认脏文档并保存快照。取消时保留旧状态。确认后停止旧工作区独占服务，递增工作区代次，再挂载目标实体。任务结果必须匹配工作区 ID 和代次。加载失败时保留可恢复快照，允许重试。配置按用户、工作区和会话逐层覆盖，凭据通过 Vault 引用。

**快照草案**　新增版本字段，保留旧字段读取器。先迁移到内存并完成校验，再原子写入新快照。持久化工厂 ID、资源引用、视图状态和比例，禁止序列化 Entity、原生句柄和明文密钥。

```json
{
  "version": 2,
  "workspace": "demo",
  "center": {
    "kind": "split",
    "axis": "horizontal",
    "ratio": 0.52,
    "first": {
      "kind": "pane",
      "active": "v1",
      "items": [{"id": "v1", "type": "api.request", "uri": "glint://api/workspaces/demo/requests/123"}]
    },
    "second": {
      "kind": "pane",
      "active": "v2",
      "items": [{"id": "v2", "type": "editor.file", "uri": "file:///D:/workspace/demo/src/main.rs"}]
    }
  },
  "docks": [{"side": "left", "active": "api.collections", "size": 280, "visible": true}]
}
```

**本地与远程**　按资源位置选择文件系统、进程执行器与文件监听后端。平台传递原始位置，只有展示层使用 `gpui_glint::paths`。同一路径在不同 WSL 发行版、SSH 主机或容器中具有不同身份。先验证 Windows 本地与 WSL，再按需接入 SSH 和 Dev Container。

```rust
pub enum ResourceLocation {
    Local(PathBuf),
    Wsl { distro: String, path: String },
    Ssh { connection_id: String, path: String },
    Container { context_id: String, path: String },
}
```

## 十一、扩展与插件边界

| 阶段 | 能力 | 准入条件 |
| --- | --- | --- |
| 静态注册 | 内置 Rust 功能贡献原生 Entity | 编译期依赖检查、注册冲突检查 |
| 可选编译 | Cargo features 组合不同发行版 | 缺失模块可恢复，禁用后不编译对应实现 |
| 独立进程与 RPC | 外部工具、语言与调试服务 | 协议协商、超时、取消、崩溃隔离 |
| WASM 评估 | 受限脚本与第三方计算 | 最小能力、内存与执行预算、显式文件和网络授权 |
| 扩展分发 | 复用已有注册与分发服务 | 版本兼容、来源校验、升级回退与撤销 |

遵循现有插件协议和宿主的生命周期。第三方模块通过声明式数据或协议交换结果，避免把 Rust ABI、GPUI Entity 或可变 App 引用暴露给外部代码。安装、启用、执行和访问凭据是不同授权点。扩展不可用时，工作台保留可恢复的资源引用。

## 十二、演进顺序

优先完成装配解耦和工作区生命周期。以 Markdown 和 HTTP 请求打通异构 Tab，再迁移工具窗口、编辑器与终端。HTTP 引擎可与布局改造并行。各阶段的代码入口、依赖、测试、回退和完成标准见[实施路线图](glint-platform-roadmap.md)。

---


## 当前实现

源码入口包括 [FeatureRegistry](../crates/glint-platform/src/lib.rs)、[CommandRegistry](../crates/glint-platform/src/command.rs)、[WorkspaceSession](../crates/glint-platform/src/workspace.rs)、[OpenerRegistry](../crates/glint-platform/src/resource.rs)、[LayoutSnapshot](../crates/glint-platform/src/snapshot.rs)、[PaneGroup](../crates/glint-platform/src/panes.rs)、[WindowViews](../crates/glint-workbench-core/src/lib.rs)、[HttpEngine](../crates/glint-http/src/lib.rs)、[宿主装配表](../crates/glint-workbench/src/application.rs)、[窄服务工厂](../crates/glint-workbench/src/application/factories.rs) 和 [WebHostState](../crates/glint-web/src/hosting.rs)。

下图的箭头表示编译依赖。工作台二进制仍承担内置模块装配职责。

```mermaid
flowchart TD
    W[glint-workbench] --> F[内置功能模块]
    W --> P[glint-platform]
    F --> P
    F --> S[领域服务与 glint-runtime]
    F --> U[gpui-glint]
    P --> U
    U --> G[GPUI]
```

| 边界 | 本次落地 | 仍由宿主负责 |
| --- | --- | --- |
| 功能注册 | 默认版的 8 个业务 crate 声明 18 个页面，宿主提供插件和设置页。FeatureRegistry 合并并校验；`glint-workbench-core` 提供窗口级懒挂载与注销，`application/factories.rs` 仅注入窄服务与导航回调 | Route、ModuleKind、跨模块事件订阅与导航分组 |
| 命令 | CommandRegistry 关联命令元数据与动作，支持撤销，面板展示、查找共用同一份数据 | GPUI Action、快捷键上下文、执行及授权 |
| 布局 | PaneGroup 管理主副栏、比例、交换和最多 40 步导航历史 | 模块能否同屏、窗口弹出、原生视图重挂载和持久化 |
| API | ApiView 是可挂载根实体，保留 Workbench 兼容导出和独立启动入口 | 共享密码箱、插件页面和跨模块事件 |
| Web | WebHostState 统一传递主窗可见性、独立窗口和主窗遮挡 | 计算窗口归属，重挂载前提供原生句柄 |

现有 glint-app 是应用管理工具，glint-ide 已有编辑器与 Git 能力，glint-plugin-host 已有插件生命周期。保留这些实现。平台契约属于 UI 侧，纯领域代码不依赖 glint-platform。注册表只接收编译进程序的可信模块，当前没有向第三方开放进程内 Rust 接口。

## 接入一个内置页面

1. 在所属 crate 的 feature.rs 或 navigation.rs 声明 `NavEntry<Page>`。单页模块使用 `NavEntry<()>`。参考 glint-api/src/navigation.rs 和 glint-db/src/feature.rs。
2. 分配稳定 id 和 saved_id。前者用于侧栏隐藏状态和命令查找，后者用于窗口恢复。标题和关键词可本地化。order 决定排序，快捷键槽位仅允许 1 到 9 或空。注册表拒绝重复页面、标识或快捷键。
3. 在 glint-workbench/src/application.rs 的 MODULES 中声明 ModuleDescriptor。register 将本地页面映射到 Route，mount 返回可挂载的 AnyView。新增整个模块时，还要注册模块首页、分屏回退页和激活逻辑。已有模块新增页面可复用原工厂。
4. 业务命令在模块的 `commands.rs` 中注册到 `FeatureCommandBus`，在宿主 `build_feature_command_bus` 中按特性调用。新增工具窗口由模块实现 `ToolWindowHandle` 并通过 `register_tool_windows` 贡献位置与视图。需要在命令面板展示时，再在 `switcher.rs` 声明入口。可用性与权限由执行端根据焦点、工作区和调用者检查。面板能搜索到某条命令不意味着 MCP 可以执行它。
5. 在模块和宿主两侧测试注册、页面恢复、命令分派以及同模块重复打开行为。避免在子视图 render 中读取宿主，状态用 setter 下发，事件通过 EventEmitter 上报。

### 布局与兼容性

- [导航目标](../crates/glint-workbench/src/destination.rs) 共用一个最多回退 40 步的历史。渲染从 `render_destination` 进入，路由交给单页或双栏布局，文档和空工作区交给分屏树与 Dock。切换路由保留已打开的文档，后台模块更新不抢占当前标签页。

- 默认版仍读写 `workbench-state.json`。关闭 Markdown 时，首次从默认版布局恢复，随后独立读写 `workbench-state-no-markdown.json`。保留 last_route、secondary_route、split_ratio、hidden_nav_ids 和旧页面 ID。agent:settings 与 api:plugins 解析到共享页，agent:vault 保留历史路由并共享密码箱导航项。
- 主页面不可用时优先提升可用副栏，两栏都不可用时回退到 Agent 会话。启动时丢弃无法恢复或与主栏共用实体的副栏。比例缺省为 0.52，有效区间为 0.28 到 0.72。
- 当前按模块挂载单个 Entity，API 的请求和历史共享实例。Project 与 Agent 会话有专用组合模式。只有资源模型和视图身份拆开后，才能安全地让同一资源出现在多个 Pane。
- WebView2 拥有独立子窗口。移交原生窗口前取消旧窗口待创建任务并隐藏子窗口，新窗口布局后再显示。主窗口菜单不遮挡已弹出的 Web 会话。Web 内部对话框仍需遮挡所在窗口的 WebView。

## 迁移验收摘要

### 1. 分离应用装配与工作台

保留 glint-workbench 二进制名称及打包入口，将具体模块的预加载、工厂和事件适配移动到装配层。工作台核心只接收注册完成的模块描述、视图工厂和服务接口。先用 Markdown 验证可选模块，再迁移 API 和 Agent。验收时移除一个可选模块仍能启动，旧布局中缺失的页面可安全跳过。

### 2. 从模块路由迁移到资源和 Item

ResourceId 标识资源，ItemId 标识打开的视图。资源标识需包括工作区作用域，例如 glint://api/workspaces/demo/requests/123。文件资源保留本地、WSL、SSH 位置，显示时使用 gpui_glint::paths，禁止改写实际 I/O 地址。凭据只保存引用。

资源打开器解析资源后，由 Pane 决定聚焦已有 Item 还是新建实例。ItemHandle 对宿主提供 AnyView、标题、脏状态、异步保存与关闭协商。先迁移 Markdown 文档，再迁移 RequestItem 和 BrowserItem。API 请求模型、执行任务和编辑草稿分别管理。验收覆盖同一请求双视图、取消关闭、保存失败和恢复已删除文件。

### 3. 工具窗口与分屏

将当前两栏 PaneGroup 演进为可递归分割的 Pane 树。每个叶子持有独立 Tab 列表，左右和上下分割按 GPUI 对应的 ResizableDivider 方向实现。Dock 提供左、右、底部停靠位。集合、历史、项目树、终端、Git 日志按 ToolWindow 注册，保存稳定 ID、位置、尺寸和可见性。用版本化快照读取旧双栏配置，迁移失败保留旧文件。验收覆盖拖拽、跨窗移交、焦点回退和 DPI 切换。

### 4. 工作区服务与执行引擎

应用管理全局配置及共享服务，窗口管理焦点与布局，工作区管理连接、索引和任务，Item 管理草稿和局部任务。切换工作区前检查未保存修改，取消任务、停止服务和监听器，保存快照后再替换实体。异步回调核对工作区代次，丢弃过期结果。

逐步把 API 请求执行从 UI 中提取到无 GPUI 依赖的 glint-http。GUI、CLI 和 MCP 共用变量解析、脚本、代理、重定向、轨迹与断言。用本地模拟服务验证不同入口得到一致结果，日志和轨迹脱敏。外部扩展优先复用现有插件协议，按能力授权，后续根据隔离需求评估 RPC 或 WASM。

## Windows 验证

```powershell
. .\packaging\windows\msvc.ps1
cargo check --locked -p glint-workbench
cargo xtask arch-check
cargo test --locked -p xtask
cargo test --locked -p glint-platform -p glint-workbench -p glint-api -p glint-web --features glint-web/webview --lib --bins --no-fail-fast
```

手工回归时使用临时工作区。恢复主副栏后尝试单栏交换、快捷键切换和前进后退。把 Web 弹出，分别在主窗和 Web 窗口打开菜单，确认侧栏订阅和原生 WebView 可见性。收回窗口后验证焦点、滚动和会话仍可用。
