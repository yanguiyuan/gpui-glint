# Glint 项目页对齐 IntelliJ IDEA 能力路线图

本文档对比当前 `glint-workbench` / `glint-agent` 项目页已具备的研发能力与 IntelliJ IDEA 的核心 IDE 体验，并按日常研发投入产出比拆分为 P0–P3 四个演进阶段。

## 一、现状能力对比

| 能力域 | Glint 项目页现状 | IntelliJ IDEA 标杆能力 | 核心差距 |
| --- | --- | --- | --- |
| **工作区与文件** | 多项目标签页、关联仓库/Worktree、SSH 远程、文件树增删改与自动刷新、选中文件自动展开定位 | 多模块视图、书签、收藏、Local History | 缺独立于 Git 的本地文件历史、书签与分屏布局持久化 |
| **编辑器体验** | 语法高亮（含插件扩展）、代码折叠、吸顶作用域、软换行、文件内查找、同名标识符高亮、外部变更自动重载 | 多光标编辑、查找替换、左右/上下分屏、括号匹配、滚动条错误/引用色块标记 | 缺分屏编辑、查找替换、多光标、滚动条标记条（Overview Ruler） |
| **导航与检索** | 全局文本/正则搜索、命令面板（`Ctrl+K`）、LSP 跳转定义与查找引用 | 导航前进/后退、最近文件、文件符号大纲、全局符号搜索、接口实现与调用层级 | 缺导航历史栈、文件符号大纲（`Ctrl+F12`）、全局符号检索与调用层级 |
| **LSP 智能编码** | stdio LSP 客户端（定义/引用）、外置格式化工具、文本转换插件 | 实时波浪线诊断与 Problems 面板、Hover 类型文档、智能补全/参数提示、跨文件 Rename、Quick Fix | LSP 协议通道已打通，但诊断、Hover、补全、重命名、Code Action 尚未接出 |
| **运行与调试** | 底部多标签终端、运行配置（`project_actions`）、后台任务面板、顶栏 CPU/内存监控 | 行号旁一键跑单测、结构化测试结果树、断点调试器（变量/堆栈/表达式求值） | 缺单测入口识别与结构化测试面板、缺 DAP 调试器 |
| **Git 版本控制** | 变更树（暂存/未暂存）、提交图、单文件历史、Stash、合并冲突、实时刷新 Diff、AI 提交信息 | 行内 Blame、Hunk 级部分暂存/撤销、Diff 内直接编辑、完整分支合并/Rebase/Cherry-pick | 缺行内 Blame、Hunk 级操作与 Diff 可编辑模式 |
| **AI 原生协作** | 嵌入式 Agent 侧栏、右键「交给 Agent 修改」、消息文件路径联动跳转行号 | AI Assistant 插件 | **Glint 差异化优势**，可进一步与诊断、单测失败和 Diff 审查打通 |

## 二、分阶段演进路线图

### P0｜高频编辑与导航补齐

目标：先补齐日常阅读与修改代码时最高频的交互短板。

- [x] **分屏编辑（Split Editor）**
  - 支持将当前标签页向右或向下拆分，支持跨分屏拖拽标签、独立滚动与焦点切换。
  - 涉及模块：`crates/glint-agent/src/project_files.rs`
- [x] **文件内查找替换（`Ctrl+H`）与全局替换**
  - 在现有文件内查找栏中增加替换输入与单个/全部替换操作；在全局搜索面板支持带预览的批量替换。
  - 涉及模块：`src/components/code_card.rs`、`src/components/file_preview.rs`、`crates/glint-agent/src/project_search_panel.rs`
- [x] **导航历史栈（前进 / 后退）**
  - 在跳转定义、标签切换、搜索定位与行号跳转时压栈，支持 `Alt+Left` / `Alt+Right` 及鼠标侧键回退与前进。
  - 涉及模块：`crates/glint-agent/src/project_files.rs`
- [x] **最近文件与文件符号大纲**
  - 命令面板支持「最近打开文件」（对齐 `Ctrl+E`）。
  - 接入 LSP `textDocument/documentSymbol` 提供当前文件结构大纲快速筛选跳转（对齐 `Ctrl+F12`）。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/commands.rs`
- [x] **编辑器高频细节**
  - 多光标批量编辑（`Alt+J` / `Ctrl+D` 依次选中下一个同名词）。
  - 括号/引号成对高亮与自动闭合。
  - 滚动条轨道（Overview Ruler）绘制搜索命中、同名引用与诊断位置色块。
  - 涉及模块：`src/components/code_card.rs`

### P1｜释放 LSP 深度智能能力

目标：充分利用现有 stdio LSP 基础设施，从「代码预览器」升级为语义感知 IDE。

- [x] **实时诊断波浪线与 Problems 面板**
  - 订阅 LSP `textDocument/publishDiagnostics`，在代码行内绘制 Error / Warning 波浪线，并在滚动条 Overview Ruler 标记错误/警告色块。
  - 编辑器下方新增可切换的「问题 (Problems)」抽屉与顶栏计数徽章，按文件聚合错误/警告并支持点击定位。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/lsp/diagnostics.rs`、`src/components/code_card.rs`、`crates/glint-agent/src/project_files/lsp_ui.rs`
- [x] **Hover 类型文档与函数签名提示**
  - 支持 `Ctrl+Q` / 右键「查看类型文档」调用 `textDocument/hover` 展示类型与注释浮窗。
  - 支持 `Ctrl+P` / 右键「查看函数签名」调用 `textDocument/signatureHelp` 展示参数签名与当前参数索引提示。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/lsp/intelligence.rs`、`crates/glint-agent/src/project_files/lsp_ui.rs`
- [x] **语义级智能补全**
  - 支持 `Ctrl+Space` / 右键「语义补全」调用 LSP `textDocument/completion`，展示带类型标签与详情的候选列表，点击后自动替换当前标识符前缀并支持撤销。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/lsp/intelligence.rs`、`src/components/code_card.rs`
- [x] **语义级引用高亮升级**
  - 有活跃 LSP 时优先使用 `textDocument/documentHighlight` 精准高亮语义作用域内的引用；无 LSP 或返回空时平滑回退到词法整词高亮。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/lsp/intelligence.rs`、`src/components/code_card.rs`
- [x] **安全重构与 Quick Fix**
  - 接入 `textDocument/rename`（`F2` 弹窗输入新名称，跨文件安全应用 `WorkspaceEdit` 并自动重载打开的未修改文件）。
  - 接入 `textDocument/codeAction`（`Alt+Enter` 快捷修复选择器，应用 `WorkspaceEdit`）。
  - 接入 `textDocument/implementation` 与 `callHierarchy/incomingCalls`（接口实现跳转与调用链查看）。
  - 涉及模块：`crates/glint-agent/src/go_definition.rs`、`crates/glint-agent/src/lsp/intelligence.rs`、`crates/glint-agent/src/project_files/lsp_ui.rs`

### P2｜测试运行与 Git 深度闭环

目标：打通「改代码 → 跑单测 → 审 Diff → 提交」全流程，减少在外部工具间切换。

- [x] **Gutter 单测运行器与结构化测试面板**
  - 自动识别 Go `Test*` / `Benchmark*`、Rust `#[test]` / `#[gpui::test]` 单测函数，在顶栏显示用例计数并支持一键运行单个用例、当前文件全部用例或仅重跑失败用例。
  - 底部新增结构化测试结果面板（通过/失败/跳过/耗时），点击失败项直达源码行。
  - 涉及模块：`crates/glint-ide/src/test_runner.rs`、`crates/glint-agent/src/project_files/p2_tools.rs`
- [x] **行内 Git Blame（Annotate）**
  - 支持在编辑器顶栏一键开关 Git Blame，悬停代码行展示最近提交哈希、提交人与摘要，点击顶栏当前行 Blame 胶囊直接打开对应 Commit Diff。
  - 涉及模块：`crates/glint-ide/src/git_blame.rs`、`crates/glint-agent/src/workspace_diff.rs`、`crates/glint-agent/src/project_files/p2_tools.rs`
- [x] **Diff 进阶操作**
  - 支持 Hunk 级部分暂存（Stage Hunk）、取消暂存（Unstage Hunk）与撤销（Revert Hunk）。
  - 支持在工作区 Diff 视图一键右侧分屏编辑源码并在保存后实时刷新变更与 Diff。
  - 涉及模块：`crates/glint-ide/src/diff_hunk.rs`、`crates/glint-agent/src/workspace_diff.rs`、`crates/glint-agent/src/project_files/p2_tools.rs`
- [x] **分支管理与 Local History**
  - 补齐分支创建、合并（Merge）、Rebase、Cherry-pick 与 Push/Pull 进度及结果反馈面板。
  - 基于本地保存快照提供独立于 Git 的时间轴 Local History 对比（Diff）与一键回滚（回滚前自动备份）。
  - 涉及模块：`crates/glint-ide/src/local_history.rs`、`crates/glint-agent/src/workspace_diff.rs`、`crates/glint-agent/src/project_files/git_branch_history.rs`

### P3｜调试器与 AI-Native 超越项

目标：补齐断点调试能力，并放大 Glint 原生 Agent 集成的独特优势。

- [ ] **DAP 调试器集成**
  - 引入标准 Debug Adapter Protocol（DAP）客户端，优先支持 `dlv`（Go）、`codelldb`（Rust）、`debugpy`（Python）。
  - 提供行号断点管理、单步步过/步入/继续、局部变量树、调用栈与 Watch 表达式。
- [ ] **AI 闭环协作（超越传统 IDE）**
  - Problems 诊断项、单测失败节点、Git 合并冲突块支持一键「交给 Agent 修复」，修改结果直接在当前 Diff/编辑器内审阅或撤销。
  - 结合 Agentspace 多仓库工作区，支持跨仓库符号定位、联动修改与统一提交检查。
