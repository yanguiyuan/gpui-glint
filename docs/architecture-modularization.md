# Glint 项目架构优化与模块解耦设计方案

本文档面向 `gpui-glint` / `glint-agent` / `glint-workbench` 的后续演进（特别是 `docs/projects-ide-roadmap.md` 中的 P1–P3 能力建设），给出**高内聚、低耦合**的渐进式重构方案，并重点设计**设置页功能模块优雅启停**的架构机制。

## 1. 背景与现状诊断

随着项目页逐步向完整 IDE 体验演进（已完成多光标、查找替换、分屏、导航历史、最近文件、符号大纲等 P0 能力），当前代码组织已暴露出 4 类结构性瓶颈：

1. **核心文件演化为巨石结构（God Object）**
   - `src/components/code_card.rs`（9,600+ 行）：同时承载文本状态、多光标与自动闭合、查找替换、同名高亮、括号匹配、JSON 折叠、Markdown 富文本链接、滚动条 Overview Ruler 与渲染布局。
   - `crates/glint-agent/src/project_files.rs`（6,000+ 行、60+ 字段）：同时管理目录树、Git 变更/图谱/Stash、文档标签页、分屏、导航历史、快速筛选面板、LSP 会话与外部文件重载。
   - `src/components/file_preview.rs`（4,300+ 行）：耦合目录树导航、代码预览/编辑、Markdown 渲染、多媒体预览与查找替换浮层。

2. **配置传播依赖逐层手动透传（Prop Drilling）**
   - 主题（`theme`）、目录样式（`toc_style`）、内容宽度（`md_content_width`）、Diff 样式（`diff_style`）等配置需要沿 `AgentWorkspace` → `ProjectsPage` → `ProjectFiles` → `Document` / `FilePreview` / `SplitPane` → `CodeCard` 逐层手写 `set_xxx`。
   - 每新增一个编辑器或功能开关都需要修改多处透传链路，极易在分屏、新建标签页或异步加载分支中漏同步。

3. **后台重资源服务缺少统一的生命周期句柄**
   - LSP 语言服务（`servers`）、Git 变更文件监听（`changes_watcher`）、顶栏本机 CPU/内存监控（`system_metrics`）散落在不同视图中。
   - 仅靠 UI 条件隐藏入口无法真正释放后台子进程、文件监听器与轮询任务，难以支撑设置页「关闭即零开销、开启即无感恢复」。

4. **`glint-agent` 职责过载且与宿主反向耦合**
   - 项目管理、Git、LSP、搜索替换、终端与编辑器外壳全部集中在 `crates/glint-agent`，并通过 `owner: Option<WeakEntity<AgentWorkspace>>` 反向回调宿主。
   - 继续叠加 P1（诊断/Hover/补全/重命名）和 P2（单测运行器/Git Blame）会显著拉长 `glint-agent` 增量编译时间并加剧循环依赖风险。

## 2. 设计原则

- **渐进式演进，不阻塞业务交付**：每阶段改动可独立编译、测试与合入，不做停摆式推倒重写。
- **单一数据源（Single Source of Truth）**：所有偏好与功能开关收口至响应式配置中心，视图按需订阅而非逐层传参。
- **RAII 驱动的优雅启停**：后台服务统一封装为带 `Drop` 清理语义的句柄，开关关闭即刻回收子进程、watcher 与异步任务。
- **单向依赖边界**：底层 UI 组件（`gpui-glint`）不感知业务；IDE 工作台与 Agent 通过窄接口（Bridge Trait / Event）协作。

## 3. 目标架构设计

### 3.1 统一响应式配置中心（`SettingsStore`）

将当前分散在各视图中的偏好与未来功能开关统一收口为版本化的 `WorkbenchSettings`，以 GPUI `Entity<SettingsStore>`（或 `Global`）形式注入工作区：

```rust
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchSettings {
    pub editor: EditorSettings,
    pub features: FeatureToggles,
    pub appearance: AppearanceSettings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorSettings {
    pub soft_wrap: bool,
    pub auto_close_pairs: bool,
    pub match_brackets: bool,
    pub highlight_symbol_occurrences: bool,
    pub overview_ruler: bool,
    pub multi_cursor: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeatureToggles {
    pub lsp_enabled: bool,
    pub lsp_languages: BTreeMap<String, bool>, // 例如 "go": true, "rust": true
    pub git_auto_watch: bool,
    pub system_metrics_bar: bool,
    pub split_editor: bool,
    pub external_formatter: bool,
    pub ai_editor_actions: bool,
}
```

**传播与持久化机制：**

- `SettingsStore` 实现 `EventEmitter<SettingsChanged>`，提供细粒度变更通知（或全量快照比对）。
- `CodeCard`、`FilePreview`、`ProjectFiles`、`ProjectsPage` 在构造时订阅 `SettingsStore`，收到变更后按需刷新，不再需要父级视图维护冗余镜像字段和链式 `set_xxx` 方法。
- `#[serde(default)]` 保证旧配置文件无缝升级，新增开关自带安全默认值。

### 3.2 设置页优雅启停机制（轻量开关 vs. 服务级生命周期）

为确保设置页切换任意功能开关时**既无闪烁也无后台资源泄漏**，按资源开销将功能分为两类：

| 类型 | 典型功能 | 开启行为 | 关闭行为 |
| --- | --- | --- | --- |
| **轻量 UI / 编辑开关** | 括号高亮、自动闭合、同名引用高亮、Overview Ruler、多光标快捷键 | 渲染与按键路径直接读取 `settings.editor.*`，即时生效 | 立即跳过对应绘制/拦截逻辑，清理已有临时高亮/多光标状态 |
| **重量后台服务开关** | LSP 语言服务、Git 自动监听、顶栏 CPU/内存监控、外部格式化、分屏 | 按当前项目 `root` 懒加载创建服务句柄并恢复监听/预热 | `Option<ServiceHandle>::take()` 触发 `Drop`：`abort()` 异步任务、终止 LSP 子进程、释放 `notify` watcher、隐藏对应 UI 入口与快捷键 |

**服务生命周期统一约定：**

```rust
pub trait ManagedFeature {
    fn is_enabled(settings: &WorkbenchSettings) -> bool;
    fn start(&mut self, root: Option<&Path>, cx: &mut Context<ProjectFiles>);
    fn stop(&mut self, cx: &mut Context<ProjectFiles>);
}
```

当 `SettingsStore` 发出变更事件时，协调器仅对开关状态发生翻转的服务执行 `start()` 或 `stop()`：

- **关闭 `lsp_enabled` 或单个语言**：立即清理 `servers` 中对应 `GoDefinitions`（触发 `Drop` 中止 worker 并 `kill_on_drop` 终止语言服务器进程），清空当前诊断/悬停状态，保留本地词法回退（如本地符号大纲）。
- **关闭 `git_auto_watch`**：释放 `changes_watcher` 与防抖任务，仍保留手动点击刷新按钮的能力。
- **关闭 `system_metrics_bar`**：停止后台采样定时器并从顶栏移除监控胶囊，零 CPU 唤醒。
- **关闭 `split_editor`**：自动安全关闭右侧分屏（若有未保存改动则先提示或转为主栏标签），隐藏分屏按钮与菜单项。

### 3.3 模块目录拆分（先内聚，再解耦）

在不改变现有对外 API 的前提下，先将三大巨石文件按职责拆分为清晰子模块：

1. **编辑器核心：`src/components/code_card/`**
   - `mod.rs`：`CodeCard` 状态定义、对外 API 与事件派发
   - `editing.rs`：文本编辑、多光标（`Alt+J` / `Ctrl+D`）、自动闭合与成对退格、查找替换
   - `analysis.rs`：同名标识符扫描、括号匹配、搜索高亮缓存
   - `folding.rs`：JSON / Markdown / 缩进折叠逻辑
   - `render.rs`：`CodeLine` 排版绘制、滚动条 Overview Ruler、右键菜单

2. **项目文件工作台：`crates/glint-agent/src/project_files/`**
   - `mod.rs`：`ProjectFiles` 协调器与主布局
   - `tabs.rs`：文档标签管理、右键菜单、关闭策略
   - `split.rs`：右侧分屏管理与独立保存联动
   - `navigation.rs`：导航历史栈（`Alt+←/→`、鼠标侧键）、最近文件（`Ctrl+E`）与符号大纲（`Ctrl+F12`）快速筛选器
   - `git_views.rs`：Git 变更树、Commit Diff、Stash、冲突视图联动
   - `lifecycle.rs`：外部文件重载、watcher 与服务启停协调

3. **通用 LSP 客户端：`crates/glint-agent/src/lsp/`**
   - 将当前 `go_definition.rs` 升格为通用多语言 LSP 子模块：
   - `client.rs`：stdio JSON-RPC 会话、进程生命周期与文件同步
   - `symbols.rs`：定义、引用与 `documentSymbol`（含本地词法回退）
   - `diagnostics.rs`（P1 预留）：`publishDiagnostics` 订阅与存储
   - `intelligence.rs`（P1 预留）：`hover`、`completion`、`signatureHelp`、`rename`、`codeAction`

### 3.4 Crate 级边界演进（中长期）

当 P1/P2 功能进入规模化开发时，将项目页 IDE 能力从 `glint-agent` 抽离为独立 crate，形成清晰的三层依赖：

```text
glint-workbench (应用外壳 / 窗口 / 设置页 / 启动装配)
   ├── glint-ide    (项目树、编辑器壳、分屏、搜索替换、LSP、Git、终端、单测/调试)
   ├── glint-agent  (大模型对话、工具编排、上下文管理)
   └── gpui-glint   (纯 UI 基础组件库：CodeCard、FilePreview、DiffCard、Tabs 等)
```

`glint-ide` 不再持有 `WeakEntity<AgentWorkspace>`，而是通过极简的 `AgentBridge` Trait（或回调集合）与 `glint-agent` 通信：

- `send_excerpt_to_chat(project, path, selection)`
- `send_file_to_chat(label, content)`
- `generate_commit_message(diff)`

当用户在设置页关闭 `ai_editor_actions` 或在纯轻量模式下运行时，只需不注入 `AgentBridge`，IDE 模块即可完全独立运行。

## 4. 分阶段实施路线

| 阶段 | 核心任务 | 验收标准 | 推荐时机 |
| --- | --- | --- | --- |
| **Phase 1：配置中心与优雅启停** | 引入 `WorkbenchSettings` 与 GPUI `Global` 配置中心；在设置页「布局」分组增加「工作台功能模块」与「编辑器行为」开关；为 LSP、Git Watcher、系统监控、分屏接入即时启停 | 切换任意开关即时生效、无内存/子进程残留、配置持久化兼容旧版本 | **已完成** |
| **Phase 2：巨石文件与 LSP 目录拆分** | 拆分 `src/components/code_card/{analysis,settings}.rs`、`crates/glint-agent/src/project_files/{split,navigation,lifecycle}.rs` 与 `crates/glint-agent/src/lsp/{symbols,diagnostics}.rs` | 行为 100% 等价，核心模块职责清晰，测试与 `cargo check` 全量通过 | **已完成** |
| **Phase 3：IDE 与 Agent Crate 解耦** | 抽离独立 `crates/glint-ide` crate（`bridge`、`settings`、`lsp`、`symbol_definition`），使用 `AgentBridge` 与 `ManagedFeature` 替换直接的 `AgentWorkspace` 反向调用 | `glint-ide` 可不依赖 `glint-agent` 独立编译与单测，工作区全量 `cargo check` 通过 | **已完成** |

## 5. 风险与注意事项

- **GPUI 视图实体复用限制**：分屏或设置重渲染时，严禁将同一个 `Entity<FilePreview>` / `Entity<CodeCard>` 同时挂载在视图树两个分支中（避免重复元素 ID 与焦点冲突），应保持独立视图实体并通过 `SettingsStore` / 文件保存事件同步状态。
- **避免过度抽象**：GPUI 视图与状态天然绑定在 `Context<T>` 上，重构优先以「子模块 + 组合结构体 + `SettingsStore` 订阅」为主，不引入过重的动态插件加载框架。
- **回归保护**：每次拆分前后运行 `gpui-glint` 与 `glint-agent` 核心单测，确保快捷键优先级（如 `Escape`、`Ctrl+F/H`、`Alt+←/→`、`Ctrl+E`、`Ctrl+F12`）与外部文件重载不回退。
