# Glint Code Review (`glint-review`) 架构与产品设计方案

本文档定义集成在 `gpui-glint` / `glint-workbench` 中的本地优先 Code Review 模块（`crates/glint-review`）的调研结论、零侵入规则存储架构、Schema 规范、跨 Crate Rust 接口及分阶段落地路线图。

## 1. 产品定位与核心目标

依托 `gpui-glint` 现有底座（`glint-ide` 的 Git/Diff/LSP、`glint-agent` 的多模型与 SubAgent、`glint-plugin*` 插件生态与 `gpui-glint` 原生 UI 组件），定制一款**本地优先、确定性引擎 + AI Agent 混合驱动、规则可持续演进**的桌面端 Code Review 产品：

- **确定性与语义互补**：高频硬规范走进程内嵌入式 AST 引擎（毫秒级、零 Token、可自动修复），复杂业务逻辑与架构规范走规则引导的 AI Agent。
- **目标仓库零侵入**：所有项目级规则、绑定关系与误报记录统一外置在 `~/.glint/review/`，不向业务仓库写入配置文件，不污染工作区或 `.gitignore`。
- **规则可持续补充与自演进**：支持自然语言一键生成规则 + 内置 Playground 验证、审查现场一键沉淀规则、误报反例自动回写以及规则健康度观测。
- **符合仓库四层架构**：严格遵循 `AGENTS.md` 与 `docs/architecture.md` 的 L1 Shell → L2 Feature View → L3 Domain/Service → L4 UI Kit 单向数据流规范，不引入与 `glint-agent` 的循环依赖。

---

## 2. 开源 Code Review 产品调研与选型结论

### 2.1 主流开源产品对比

| 产品 / 项目 | 许可证 | 技术栈与定位 | 规则扩展机制 | 优势与局限 |
| :--- | :--- | :--- | :--- | :--- |
| **Alibaba OpenCodeReview** (`alibaba/open-code-review`) | Apache-2.0 | 混合架构 CLI（确定性管道 + LLM Agent） | 四层规则优先级（Ad-hoc > Project > User-global > Built-in），按路径与文件类型确定性分发 | 独立反思模块与外部定位模块显著降低幻觉与行号漂移；支持 Delegation Mode 复用宿主 Agent 模型。无原生桌面 UI |
| **PR-Agent / Qodo Merge OSS** (`The-PR-Agent/pr-agent`) | MIT | Python，开源 AI PR 机器人（10k+ Stars） | 开源版支持 `extra_instructions` 与 Agent Skills (`SKILL.md`)；文档体系提供分层 `best_practices.md` 与历史 PR 自动提炼 | 多平台（GitHub/GitLab/Bitbucket 等）与 LiteLLM 多模型兼容好；纯自然语言规则缺少严格严重级与确定性门禁，自托管偏重 CI/Webhook |
| **Kodus** (`kodustech/kodus-ai`) | 开源自托管 | NestJS + Next.js + Worker + CLI | **Kody Rules**（自然语言规则，按组织/仓库/路径/范围生效）；**Kody Issues** 跨 PR 追踪未修复建议 | 带 Cockpit 规则健康度看板与 Token 统计，支持本地 CLI；完整服务端部署依赖较重（Docker 8GB+ RAM） |
| **ast-grep** (`ast-grep/ast-grep`) | 开源 | **Rust + Tree-sitter**，结构化 AST 搜索/Lint/重写 | 类源码 YAML 规则，支持原子（`pattern`/`kind`）、关系（`inside`/`has`）、组合（`all`/`any`/`not`）与 `fix` 自动修复 | 毫秒级多核执行，提供 `ast-grep-core` / `ast-grep-config` Rust crate（v0.51.4，MSRV 1.90），可直接嵌入 Rust 1.95 的 `gpui-glint`；无跨文件语义推理 |
| **Semgrep CE** | LGPL-2.1 | 轻量级 SAST 引擎（14k+ Stars，30+ 语言） | 类源码 YAML 规则，内置 3,000+ 社区安全/框架规则 | 安全规则库极丰富、扫描快；开源 CLI 缺跨文件污点分析，适合作为外部 SARIF 扫描器按需接入 |
| **Reviewdog** (`reviewdog/reviewdog`) | MIT | Go，通用 Linter 胶水层（~9.7k Stars） | 统一消费 **SARIF 2.1.0 / RDFormat (`rdjson`)**，按 Git Diff 过滤仅报告变更行并支持代码修复建议 | 非常适合老项目渐进式引入严格规则（只卡增量代码）；本身不做分析，只做聚合与 Diff 过滤 |
| **Gito / Shippie / ai-code-review** | MIT | 轻量化 AI Review CLI / CI | 配置文件/提示词定制，支持 Ollama、vLLM、llama.cpp 等本地推理 | 部署极简、数据不出内网；缺少规则资产化管理与复杂上下文检索 |

### 2.2 架构选型取舍

1. **采用“混合三段式”而非纯 Prompt**：借鉴 OpenCodeReview，将文件过滤与规则路由做成确定性工程（Rule-Guided Dispatch），仅对命中规则的文件并发调用 AI，并增加独立反思阶段（Independent Reflection）过滤幻觉与行号漂移。
2. **原生嵌入 `ast-grep`**：直接依赖 `ast-grep-core` / `ast-grep-config` / `ast-grep-language`，在进程内完成 AST 扫描与 `fix` 生成，零子进程启动开销。
3. **以 SARIF 2.1.0 兼容外部生态**：借鉴 Reviewdog，将 `cargo clippy`、`golangci-lint`、`eslint`、`semgrep` 等外部静态分析输出统一映射为 `ReviewFinding`，并按 Diff 变更行过滤。

---

## 3. 系统分层与 `crates/glint-review` 目录结构

### 3.1 Crate 依赖边界

- `crates/glint-review` 直接依赖：`gpui-glint`、`glint-ide`、`glint-runtime`、`ast-grep-core`、`ast-grep-config`、`ast-grep-language`、`rusqlite`、`toml`、`serde_yaml`、`globset`、`sha2`。
- **`glint-review` 不直接依赖 `glint-agent`**：通过 `ReviewAgentBridge` 窄 trait（仿照 `glint_ide::bridge::AgentBridge`）解耦，由 `glint-workbench` 在 L1 层装配并注入。

### 3.2 目录结构

```text
crates/glint-review/
├── Cargo.toml
└── src/
    ├── lib.rs                        # 导出 ReviewView, ReviewSidebar, ReviewEvent, ReviewAgentBridge
    ├── bridge.rs                     # 窄桥接 trait: ReviewAgentBridge（复用 glint-agent 模型、右侧修复、LSP）
    │
    ├── # ── L3 Domain/Service（纯 Rust，零 `use gpui`）──────────────────────
    ├── model.rs                      # ReviewTarget, ReviewRule, ReviewFinding, FindingSeverity, FixPatch, RuleMetrics
    ├── fingerprint.rs                # 零侵入仓库指纹：归一化 Git Remote URL / 规范化本地路径 -> <slug>-<hash8>
    ├── binding.rs                    # ~/.glint/review/projects/<key>/binding.toml 读写与合并解析
    ├── rule_store.rs                 # 四层规则加载、去重覆盖与文件热监听
    ├── rule_parser.rs                # AST YAML 解析 + AI Markdown Frontmatter 解析 + 规则校验
    ├── ast_engine.rs                 # 内嵌 ast-grep-core / ast-grep-config 扫描与 TextEdit 生成
    ├── sarif.rs                      # SARIF 2.1.0 / RDFormat 导入器
    ├── diff_mapper.rs                # 复用 glint_ide::diff_hunk 对齐行号，支持 added / modified_file / full 过滤
    ├── ai_pipeline.rs                # Rule-Guided Dispatch -> 文件级并行审查 -> Independent Reflection
    ├── rule_sync.rs                  # ~/.glint/review/subscribed/ 团队规则仓 git pull 与只读同步
    ├── storage.rs                    # ~/.glint/review/review.sqlite3（审查历史、误报屏蔽、规则健康度指标）
    │
    └── # ── L2 Feature View（严格以 `_ui` 结尾，独立 Entity + Render + EventEmitter）──
        └── review_ui/
            ├── mod.rs                # ReviewView, ReviewSidebar（无状态代理）, ReviewEvent
            ├── target_bar.rs         # 审查目标切换（Working Tree / Staged / Branch / Commit）与触发控制
            ├── findings_view.rs      # 按文件/严重度/规则分组的结果列表与 Diff 跳转
            ├── rule_manager_view.rs  # 四层规则浏览器、启停开关、Profile 绑定、健康度指标
            ├── rule_wizard_dialog.rs # 自然语言一键生成规则 + 内置 Playground 即时验证弹窗
            ├── feedback_ops.rs       # 标记误报回写反例 / 人工点评一键沉淀规则 / 一键应用 Fix
            └── tests.rs              # #[gpui::test] 交互与 EventEmitter 侧效应测试
```

---

## 4. 零侵入存储与项目绑定方案

沿用 `glint-req` / `glint-agent` 在 `~/.glint/`（`gpui_glint::paths::home_dir().join(".glint")`）集中落盘的约定，所有规则与配置完全外置，**目标业务仓库零文件、零 `.gitignore` 修改**。

### 4.1 外置目录树

```text
~/.glint/review/
├── review.sqlite3                  # 审查历史、误报屏蔽指纹、规则命中/采纳统计、项目绑定索引
├── global/rules/                   # 用户全局规则（跨所有项目生效）
├── profiles/                       # 可复用的领域/技术栈规则集（如 go-im-backend、rust-gpui）
│   ├── go-im-backend/rules/
│   └── rust-gpui/rules/
├── subscribed/                     # 订阅的远端团队规则仓库（自动 git pull / 插件包更新）
│   └── team-review-rules/
└── projects/                       # 零侵入项目级专属规则（按仓库指纹隔离）
    └── <repo-slug>-<hash8>/
        ├── binding.toml            # 仓库指纹、关联的 profiles、对下层规则的启停与严重度覆写
        └── rules/                  # 该项目专属的 AST YAML / AI Markdown 规则
```

### 4.2 仓库指纹识别（兼容多克隆与 Git Worktree）

1. **优先按归一化 Git Remote URL 匹配**：读取 `origin` 并归一化协议、端口与 `.git` 后缀（例如将 `git@gitlab.internal:im/woa-im-logic.git` 与 `https://gitlab.internal/im/woa-im-logic` 统一为 `gitlab.internal/im/woa-im-logic` 后取短哈希）。同一仓库在不同盘符克隆或开启多个 `git worktree` 时自动共享同一份项目级规则。
2. **回退按规范化本地路径匹配**：对无 remote 的纯本地目录，经 `gpui_glint::paths` 剥离 Windows `\\?\` 前缀并规范化后生成指纹。
3. **只读感知仓库既有规范**：若目标仓库已存在 `AGENTS.md` / `CLAUDE.md` 等既有文件，可通过 `binding.toml` 中的 `read_repo_agent_docs = true` 只读引用作为上下文补充，绝不反向写入业务仓库。

### 4.3 规则优先级（含外部项目规则只读识别）

按优先级从高到低合并，同 `id` 规则高优先级覆盖低优先级，支持在 `binding.toml` 中按 `id` 单独禁用下层规则：

1. **临时规则（Ad-hoc）**：单次审查弹窗临时输入的专项检查要求。
2. **外置项目专属规则（本地覆写）**：`~/.glint/review/projects/<repo-key>/rules/`（所有新建、编辑、误报排除规则仅写入此处，不修改业务仓库）。
3. **项目仓库外部规则（只读识别）**：自动扫描目标仓库下的 `.glint/review/rules/`（最高）、`.glint/review/`、`.agents/review/rules/`、`.agents/review/`（最多向下 3 层、256 个规则文件，跳过 `README.md` / `CHANGELOG.md` / `binding.toml` / `config.toml` 及隐藏文件）。Glint 绝不写入或删除这些文件；用户在 UI 中编辑或关闭某条仓库规则时，覆写结果会保存在 `~/.glint/review/`。
4. **绑定的 Profile 与订阅规则包**：`profiles/` 与 `subscribed/`（按绑定顺序合并；团队可维护独立规则仓或通过 `glint-plugin-registry` 分发）。
5. **用户全局 + 内置默认规则**：`global/rules/` + 随二进制内置的语言默认规则集。

---

## 5. 配置文件与规则 Schema 规范

### 5.1 项目绑定文件：`binding.toml`

路径：`~/.glint/review/projects/<slug>-<hash8>/binding.toml`

```toml
schema_version = 1

[project]
display_name = "woa-im-logic"
remote_key = "gitlab.internal/im/woa-im-logic"
known_paths = [
  "D:/Workspace/IM/woa-im-logic",
  "D:/Workspace/IM/woa-im-logic-wt-fix",
]

[rules]
profiles = ["go-im-backend", "security-baseline"]
subscribed_packs = ["team-review-rules"]
read_repo_agent_docs = true
# Diff 过滤模式: "added" | "modified_file" | "full"
diff_filter_mode = "added"

[overrides]
disabled_rules = [
  "builtin/go-comment-exported-func",
]

[overrides.severity]
"go-im-backend/no-context-background-in-handler" = "error"

[ignore]
paths = ["**/pb/**", "**/*_mock.go", "vendor/**"]
```

### 5.2 AST 确定性规则 Schema（`.yaml`，兼容原生 `ast-grep`）

路径示例：`~/.glint/review/profiles/go-im-backend/rules/no-defer-in-loop.yaml`

```yaml
id: go-im-backend/no-defer-in-loop
language: go
severity: error                      # error | warning | info
message: "禁止在循环体内直接使用 defer，资源会延迟到函数退出才释放"
note: "请将循环体逻辑提取为独立函数，或在循环末尾显式调用 Close()。"

metadata:
  engine: ast
  title: "循环内禁止使用 defer"
  category: reliability              # security | reliability | performance | architecture | style
  paths: ["**/*.go"]
  exclude_paths: ["**/*_test.go"]
  tags: ["go", "resource-leak"]

rule:
  kind: defer_statement
  inside:
    kind: for_statement
    stopBy: end
    not:
      inside:
        kind: func_literal
        stopBy: end

# 可选自动修复模板（简单替换直接提供 fix，复杂重构交由 AI 修复）
# fix: "..."

# 内置单测用例，供 Playground 即时验证规则正确性
tests:
  valid:
    - |
      for _, f := range files {
          func() { defer f.Close() }()
      }
  invalid:
    - |
      for _, f := range files {
          defer f.Close()
      }
```

### 5.3 AI 语义规则 Schema（`.md`，YAML Frontmatter + 结构化检查说明）

路径示例：`~/.glint/review/projects/woa-im-logic-a1b2c3d4/rules/rpc-idempotency.md`

```markdown
---
id: woa-im-logic/rpc-write-idempotency
engine: ai
title: "写接口与消息消费必须保证幂等性"
severity: warning
category: reliability
languages: ["go"]
paths:
  - "internal/service/**"
  - "internal/consumer/**"
exclude_paths:
  - "**/*_test.go"
# Diff 命中以下正则之一才注入该规则，避免无关文件消耗 Token
diff_triggers:
  - "Insert|Update|Publish|SendMsg|Consume"
tags: ["im", "idempotency", "rpc"]
---

## 检查要点
1. 新增或修改的 RPC 写方法、MQ 消费逻辑，必须校验请求唯一键（如 `msg_id` / `client_msg_id` / `seq`）或使用数据库唯一约束防重。
2. 禁止在未校验幂等键的情况下直接执行余额扣减、消息入库或状态机单向流转。

## 反例（Bad）
```go
func (s *MsgService) SaveMessage(ctx context.Context, req *SaveReq) error {
    return s.repo.Insert(ctx, req.ToEntity()) // 重试会产生重复消息
}
```

## 正例（Good）
```go
func (s *MsgService) SaveMessage(ctx context.Context, req *SaveReq) error {
    return s.repo.InsertIgnoreByClientMsgID(ctx, req.ClientMsgID, req.ToEntity())
}
```

## 误报排除（False Positive Guards）
<!-- 用户在 UI 点击“标记误报”时，自动追加排除条件到此区块 -->
- 纯只读查询接口（`Get*` / `List*` / `Query*`）不适用本规则。
- 仅修改日志打印或监控打点、未改变写入逻辑的 Diff 跳过。
```

### 5.4 规则持续新增与演进的 4 条闭环

1. **AI 辅助写规则 + Playground 验证**：在 `RuleWizardDialog` 输入一句自然语言，由模型判断生成 AST YAML 或 AI Markdown 规则，并附带正/反单测在内置 Playground 验证通过后保存。
2. **审查现场一键沉淀**：在 Diff 中人工补充评论可一键提炼为项目级规则；对 AI 误报点击“标记误报”并填写理由时，自动将反例回写到对应 AI 规则的 `False Positive Guards` 区块。
3. **从 Git 历史自动提炼草案**：扫描近期修复 Commit 或历史 Review 记录生成 `Pending` 规则草案，经人工确认后启用。
4. **规则健康度看板**：本地 SQLite 统计每条规则的触发次数、采纳率、误报率与平均 Token 消耗，辅助定期清理低信噪比规则。

---

## 6. 与 `glint-ide` 和 `glint-agent` 的 Rust 接口设计

### 6.1 复用 `glint-ide`（Diff 采集、行号对齐与原子修复）

```rust
// crates/glint-review/src/diff_mapper.rs
use glint_ide::{
    change,
    diff_hunk::{self, DiffHunk},
    lsp::intelligence::{TextEdit, WorkspaceEdit, apply_workspace_edit},
};
use gpui_glint::components::{DiffLine, DiffLineKind};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewTarget {
    WorkingTree,
    Staged,
    BranchDiff { base: String },
    CommitRange { base: String, head: String },
}

#[derive(Clone, Debug)]
pub struct FileDiffContext {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub language: Option<String>,
    pub raw_unified_diff: String,
    pub hunks: Vec<DiffHunk>,
    pub diff_lines: Vec<DiffLine>,
    /// 新文件中本次新增/变更涉及的 1-indexed 行号集合，供 AST/SARIF 过滤与 AI 行号校验
    pub added_new_lines: BTreeSet<usize>,
}

impl FileDiffContext {
    pub fn from_raw_diff(root: &Path, rel_path: String, raw_diff: String) -> Self {
        let abs_path = root.join(&rel_path);
        let hunks = diff_hunk::parse_unified_hunks(&raw_diff);
        let diff_lines = diff_hunk::unified_diff_lines(&raw_diff);
        let added_new_lines = diff_lines
            .iter()
            .filter(|l| l.kind == DiffLineKind::Added)
            .filter_map(|l| l.new_number)
            .collect();
        let language = change::language(Path::new(&rel_path)).map(str::to_owned);
        Self {
            rel_path,
            abs_path,
            language,
            raw_unified_diff: raw_diff,
            hunks,
            diff_lines,
            added_new_lines,
        }
    }
}

/// AST 自动修复复用 glint_ide::lsp::intelligence::apply_workspace_edit 原子落盘
pub fn apply_finding_fix(abs_path: &Path, edits: Vec<TextEdit>) -> Result<(usize, usize), String> {
    let mut changes = BTreeMap::new();
    changes.insert(abs_path.to_path_buf(), edits);
    apply_workspace_edit(&WorkspaceEdit { changes })
}
```

### 6.2 对接 `glint-agent`（窄桥接 `ReviewAgentBridge`）

```rust
// crates/glint-review/src/bridge.rs
use glint_ide::async_job::Job;
use gpui::App;
use std::{path::PathBuf, rc::Rc};

#[derive(Clone, Debug)]
pub struct ReviewLlmRequest {
    pub model_override: Option<String>,
    pub system_prompt: String,
    pub user_prompt: String,
    pub json_mode: bool,
    pub max_tokens: u32,
}

#[derive(Clone, Debug)]
pub struct ReviewLlmResponse {
    pub content: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub model_used: String,
}

#[derive(Clone, Debug)]
pub struct SymbolContextRequest {
    pub repo_root: PathBuf,
    pub rel_path: String,
    pub line: usize,
    pub symbol_name: String,
}

/// 由 glint-workbench 在 L1 层实现并注入给 ReviewView，彻底解耦 glint-review 与 glint-agent
pub trait ReviewAgentBridge: 'static {
    /// 复用 glint-agent 的 provider::Config 与 glint_ide::async_job::Job 发起单次审查/反思/规则生成请求
    fn complete_review_prompt(
        &self,
        req: ReviewLlmRequest,
        cx: &App,
    ) -> Result<Job<ReviewLlmResponse>, String>;

    /// 返回当前工作台已配置的可用模型列表
    fn available_models(&self, cx: &App) -> Vec<String>;

    /// 将某条 Finding 发送到当前项目右侧 Agent 侧边栏执行深度修复
    fn send_finding_to_agent(
        &self,
        repo_root: PathBuf,
        title: String,
        prompt_markdown: String,
        cx: &mut App,
    );

    /// 可选：桥接到 glint-ide LSP / symbol_definition 拉取跨文件符号定义
    fn lookup_symbol_definition(
        &self,
        _req: SymbolContextRequest,
        _cx: &App,
    ) -> Option<Job<String>> {
        None
    }
}

pub type ReviewAgentBridgeHandle = Rc<dyn ReviewAgentBridge>;
```

### 6.3 L1 宿主事件与 Diff 内联挂载

```rust
// crates/glint-review/src/review_ui/mod.rs
pub enum ReviewEvent {
    /// 点击某条 Finding，通知 Projects 页打开对应 Diff 并跳转到目标行
    OpenFileAtLine {
        repo_root: PathBuf,
        rel_path: String,
        line: usize,
    },
    /// 同步审查任务进度到 workbench 底部 background_tasks 状态条
    JobStatusChanged {
        running: bool,
        summary: String,
    },
}
```

- **导航与装配**：在 `glint-workbench/src/navigation.rs` 与 `modules.rs` 注册独立 Review 页面，同时在 `Projects` Diff 视图中提供一键触发审查入口。
- **Diff 内联渲染**：渲染 `DiffCard` 时通过只读回调查询 `(repo_root, rel_path)` 对应的 `Vec<ReviewFinding>`，在对应变更行下方渲染轻量卡片（复用 `RoundedCard` / `Badge`），提供**一键应用 Fix / 交给右侧 Agent 修复 / 标记误报回写规则**快捷操作。

---

## 7. 审查执行流水线

1. **Stage 0 — Diff 采集与过滤**：复用 `glint-ide` 提取 Working Tree / Staged / Branch / Commit Range 的变更 Hunk 与行号映射，按全局与 `binding.toml` 的忽略列表跳过 lockfile、生成代码与二进制文件。
2. **Stage 1 — 规则确定性路由（Rule-Guided Dispatch）**：依据文件路径 glob、语言与 `diff_triggers` 确定性匹配出每个文件需要执行的 AST 规则集与 AI 规则集。
3. **Stage 2 — 双通道并行分析**：
   - **确定性通道**：在 Tokio 后台任务中运行内嵌 `ast-grep` 扫描与可选外部 SARIF 工具，按 `diff_filter_mode` 过滤增量问题。
   - **AI 语义通道**：通过 `ReviewAgentBridge` 按文件/模块并发调用模型，仅携带命中的语义规则，必要时按需拉取 LSP 符号定义。
4. **Stage 3 — 独立反思与行号校验（Independent Reflection）**：独立于分析上下文，用轻量校验核对每条 AI Finding 的文件路径、行号范围与 Diff 源码是否一致，剔除幻觉与已屏蔽的历史误报。
5. **Stage 4 — 结果呈现与反馈落盘**：写入 `review.sqlite3` 并在 `ReviewView` 与 `DiffCard` 中同步展示，记录采纳与误报指标，驱动规则库持续优化。

---

## 8. 分阶段实施路线图

| 阶段 | 周期建议 | 核心交付 |
| :--- | :--- | :--- |
| **Phase 1: 核心闭环 MVP** | 2–3 周 | 创建 `crates/glint-review` 并注册到 workspace；实现 `fingerprint`、`binding`、`rule_store` 与嵌入式 `ast-grep` 扫描/自动修复；打通 `ReviewAgentBridge` 基础 AI 规则审查；接入 `glint-workbench` 导航与 `DiffCard` 内联展示及基础规则管理页 |
| **Phase 2: 精准度与规则自演进** | 2–3 周 | 引入文件级并行 AI 审查、LSP 跨文件符号上下文拉取与 Independent Reflection 去噪；落地 `RuleWizardDialog`（自然语言生成规则 + Playground 即时验证）与“一键沉淀规则 / 误报反例回写”闭环；增加 SQLite 审查历史与未改动 Hunk 缓存 |
| **Phase 3: 生态扩展与团队协作** | 按需迭代 | 支持 SARIF 2.1.0 导入（Clippy / golangci-lint / Semgrep / ESLint）；接入 `~/.glint/review/subscribed/` 团队规则仓同步与 `glint-plugin-registry` 规则包分发；参考 `glint-req` 插件模式对接内部 GitLab / Gerrit / GitHub MR 拉取与评论回写；上线规则健康度看板与 Git 历史规则提炼 |
