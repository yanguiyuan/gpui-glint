# Glint Workbench

将 Glint API 和 Glint Agent 集成到一个原生窗口，用统一侧边图标栏切换功能。

顶栏“后台任务”使用共享 `BackgroundTasksMenu`，统一列出 Agent 会话、项目操作、项目终端、命令进程（仅限显式后台命令）、API 请求和代理服务。已结束任务保留并显示状态，点击跳转查看后才移除；运行中点击不会移除。点击任务会切换到对应页面、会话或面板，保留原有运行实例。

在仓库根目录运行：

```sh
make dev
```

Windows 会先加载 Visual Studio x64 C++ 工具链，再运行 `cargo run -p glint-workbench`。

## 可选功能

默认启用 WebView 与 Markdown 编辑器。Windows 下先加载 `. .\packaging\windows\msvc.ps1`。

| 构建 | 命令 |
| --- | --- |
| 完整版 | `cargo build --locked -p glint-workbench` |
| 仅关闭 Markdown 编辑器 | `cargo build --locked -p glint-workbench --no-default-features --features webview` |
| 仅关闭原生 WebView | `cargo build --locked -p glint-workbench --no-default-features --features markdown` |
| 同时关闭两项 | `cargo build --locked -p glint-workbench --no-default-features` |

关闭 Markdown 编辑器后，快捷键 5 留空，其他页面编号不变。命令行拒绝文件参数和关联操作，空参数仍可唤醒已有窗口。精简版首次读取完整版布局，之后保存到 `workbench-state-no-markdown.json`，不会覆盖完整版的 `workbench-state.json`。此开关只裁剪独立编辑器，其他功能中的 Markdown 渲染仍可用。

## macOS 安装包

安装 Rust 和 Xcode Command Line Tools 后，在仓库根目录执行：

```sh
make macos-installer
# 或显式指定产品
make macos-installer PRODUCT=workbench
```

构建本机架构的 release 程序，生成带图标的 `.app`、拖拽安装的 `.dmg` 和 SHA-256 校验文件。版本读取 `crates/glint-workbench/Cargo.toml`，产物位于 `target/macos-workbench-installer/output/`；设置了 Cargo target-dir 时跟随该目录。`make mac-installer` 是同一命令的别名。

默认使用本地 ad-hoc 签名。可用 `GLINT_CODESIGN_IDENTITY="Developer ID Application: ..." make macos-installer` 指定签名证书；脚本不提交 Apple 公证。Apple Silicon 和 Intel Mac 分别生成 arm64 和 x86_64 包，不生成 Universal 包。

`make macos-installer PRODUCT=api` 构建独立 Glint API，产物仍位于 `target/macos-installer/output/`。原 API 打包脚本和 `GLINT_API_CODESIGN_IDENTITY` 环境变量继续可用。

## Windows 安装包

在 Windows 上安装 Inno Setup 6 后，从仓库根目录执行：

```sh
make win-installer PRODUCT=workbench
```

命令构建 Windows x64 release 程序，打包当前用户安装的 setup，并生成 SHA-256 校验文件。默认版本读取本项目 `Cargo.toml`。产物位于 `target/windows-workbench-installer/output/Glint-Workbench-<版本>-windows-x64-setup.exe`，校验文件为同名 `.exe.sha256`。

安装流程和 Inno Setup 模板统一位于 `packaging/windows/`，产品名称、安装标识和路径由 `products.psd1` 配置。可用 `powershell -File packaging/windows/build-windows.ps1 -Product workbench -Plan` 只查看构建参数。

支持 `VERSION`、`ISCC`、`POWERSHELL` 覆盖，例如：`make win-installer PRODUCT=workbench VERSION=0.1.0 ISCC="C:/Program Files (x86)/Inno Setup 6/ISCC.exe"`。脚本会校验版本、静态链接 MSVC 运行库，并下载和校验 Microsoft WebView2 安装引导程序。安装目录、快捷方式及卸载标识独立于 Glint API。

## 导航与顶部栏

侧栏上半部分保留全部模块平铺（Agent、API 与工具资源），并采用紧凑间距及可点击的上下滚动边界提示。底部固定提供 Git 日志、项目终端、插件管理、Agent 设置、自定义侧栏模块和主题切换，并以分隔线与业务入口区分。点击“自定义侧栏模块”可按需隐藏不常用入口（核心的 Agent 会话与 Agent 设置不可隐藏），隐藏后的模块仍可通过全局快捷切换器直达。选中图标随页面变化，主题同时应用到全部模块。深色模式默认使用“午夜黑”（`dark-midnight`），浅色模式沿用月光白。午夜黑使用冷黑面板、浅蓝选区和薄荷绿新增标记，代码、差异视图及终端随主题切换。

- **全局快捷切换器**：`Cmd+Shift+P`（macOS）/ `Ctrl+Shift+P`（Windows / Linux），或点击顶栏“Glint Workbench”旁的当前模块胶囊，可搜索并跳转到全部模块或执行工作台操作。
- **数字键快速切换**：`Cmd+1..9`（macOS）/ `Ctrl+1..9`（Windows / Linux）依次直达 Agent 会话、项目、API 请求、数据库管理、Markdown 文档、需求管理、AI 网页、密码箱和插件管理。
- **多上下文并行（分屏 + 独立窗口 + 路由回跳）**：
  - **跨模块左右分屏**：`Alt/Option + 点击` 侧栏图标、右键图标选择「在右侧分屏打开」，或按 `Cmd+Alt+\` / `Ctrl+Alt+\` 开关双栏对照（支持拖拽调宽、左右互换、`Cmd+Alt+Shift+\` 交换两栏），分屏布局会自动持久化。
  - **项目 + Agent 同屏协作**：会话页顶栏新增「项目 + Agent 同屏」入口，与项目页右侧 Agent 对话抽屉互通；分屏操作 `Agent 会话 ↔ 项目` 会自动切换到原生同屏协作模式。
  - **独立辅助窗口**：右键侧栏图标或在分屏顶栏点击弹出按钮，可将任意模块移至独立窗口（适合双屏）；主窗口显示「置前 / 收回主窗口」占位卡，确保同一模块零冲突同步。
  - **路由前进/后退**：`Cmd+[` / `Cmd+]`（Windows / Linux 为 `Ctrl+[` / `Ctrl+]`）或顶栏胶囊旁箭头快速回跳最近页面。
  - **数据库连接非模态抽屉 + DSN 一键解析**：新建/编辑连接不遮挡侧栏，切页与分屏时自动保留草稿；支持粘贴 `mysql://`、`postgres://`、`jdbc:`、Go `user:pass@tcp(host:port)/db`、Postgres KV 与 SQLite 路径一键拆填。
- **窗口与页面状态记忆**：窗口尺寸、位置、最大化状态、上次访问模块、分屏副屏与比例及侧栏模块显隐配置会自动保存到应用数据目录下的 `workbench-state.json`，下次启动时自动恢复。

API 请求页顶部显示工作区、命令搜索、环境选择、后台任务和记录开关；环境、代理、插件和 MCP 页隐藏请求专用控件。密码箱隐藏工作区控件。Agent 会话页显示项目、会话搜索和 Provider；日程页隐藏这些控件；设置页保留设置搜索。窗口标题保持 Glint Workbench。

两个模块的 GPUI entity 在切换时保持存活，请求草稿、会话输入和后台任务不会因切换而重建。原生 HTML 预览在离开 API 时隐藏。编辑和持久化继续复用原模块实现。

## 模块与业务边界

API 和 Agent 提供 `WorkspaceSlots`（顶部栏、侧栏、内容、侧栏尺寸和主题）；Workbench 注入同一个 `ShellRenderer`，统一组装 `AppLayout`、品牌标题、导航及窗口控件。独立应用未注入宿主时自行创建外壳。切换 API 工作区也会保留宿主外壳。

页面状态由各模块的 `Page` 枚举表示，宿主使用 `Route::Api(Page)` / `Route::Agent(Page)`。互斥页面不再通过多个 `show_*` 布尔值组合。主题和导航通过模块通知同步，宿主 `render` 只选择当前模块。宿主仅在页面或主题变化时刷新导航，流式消息等模块内部更新不再触发整个 Shell 刷新。密码箱主题和显隐通过状态通知更新，不在 render 中更新其他 Entity。

`glint-api/src/workspace_service.rs` 中的 `ApiWorkspace` 持有工作区业务数据、集合／目录／请求与环境操作、版本追加、持久化、工具参数校验和脱敏审计；这些操作不依赖窗口或 GPUI Context。`workspace_adapter.rs` 将工具调用衔接到服务和现有执行器，刷新界面与调用历史。输入控件同步、窗口选择、HTTP／WebSocket 的 GPUI 任务编排以及 `ui_set` 等界面效果仍由适配层处理。

内置 Agent 调用直接返回执行结果；只有外部 MCP 传输继续使用其响应通道。两种入口共用命令校验、业务服务和审计规则，不再为进程内调用构造同步回复通道。

## Agent 操作 API

Agent 页面自动注册 Glint API 已有的全部 `glint_*` MCP 工具，可直接查询和修改当前 API 工作区的集合、目录、请求、环境及历史，也可以发送请求并查询执行结果。例如：“创建一个测试集合，新增 GET 请求，然后发送并检查响应”。无需配置 MCP 服务，也无需先打开项目。

`ToolRegistry` 统一组合普通工具、宿主工具和远程工具，缓存每次请求的宿主目录快照；`mcp::Client` 只负责远程 MCP 的连接、发现和调用。工具定义、批准判定和执行使用同一份宿主目录，避免反复构造 catalog。

内置工具通过进程内通道调用当前 API entity，复用 MCP 的参数校验、业务处理、脱敏和调用历史；修改会同步到 API 页面。外部 MCP 配置仍可使用，配置或连接失败不会移除内置 API 工具。兼容 OpenAI、Anthropic 和 ChatGPT Provider，定时任务和子代理沿用同一工具连接。

“请求批准”模式下，写操作、发送请求及显式读取敏感信息需要批准；普通只读操作直接执行。自动批准和完全访问权限模式沿用原有行为。调用会显示在 Agent 工具记录中，API 的 MCP 调用历史中来源标记为 `Glint Workbench Agent`。取消会话后，尚未开始的排队调用不会继续修改工作区；已经启动的 HTTP / WebSocket 任务使用原有 API 工具查询或取消。30 秒超时覆盖排队及返回结果：排队超时明确表示未执行；开始执行后等待超时表示结果未确认，提示查询状态／调用历史，避免盲目重试写操作。

## 项目编辑器导航

使用 `Ctrl + Alt + ←` 返回上一处，`Ctrl + Alt + →` 前进到下一处。macOS 的 Alt 对应 Option。可在 **Agent 设置 → 键盘快捷键** 中修改。

历史记录包括跳转定义、打开搜索结果和切换文件。后退后跳转到新位置会清空前进记录；切换项目时重置历史。

在本地项目文件中右键点击标识符，选择「转到定义」或「查看引用」。引用结果按文件和行分组显示在搜索侧栏，点击即可定位。语言服务不可用时会标注为全词搜索，此时可能包含声明、注释或同名符号。查询使用已保存的文件内容。

## 语言服务与格式化

在 **Agent 设置 → 语言服务与格式化** 中编辑 JSON，点击「保存并应用」。配置保存在 Agent 数据目录的 `language-tools.json`，对已打开和新打开的本地项目文件生效，不从项目目录读取启动命令，不作用于 SSH 项目。示例：

```json
{
  "js": {
    "languageId": "javascript",
    "server": ["typescript-language-server", "--stdio"],
    "formatter": ["prettier", "--stdin-filepath", "{file}"]
  },
  "py": { "languageId": "python", "server": ["pyright-langserver", "--stdio"], "formatter": ["black", "-"] },
  "rs": { "formatter": [] }
}
```

- 键为不带点的小写扩展名。省略字段沿用默认值：Go 使用 `gopls serve` 和 `gofmt`，Rust 使用 `rust-analyzer` 和 `rustfmt`，JSON 使用内置格式化。`[]` 单独关闭对应工具，如上例仅关闭 Rust 格式化。
- 先自行安装可信工具。数组第一项是 PATH 中的程序名或绝对路径，后续每项是一个参数，不经过 shell。工作目录为项目根目录。
- 打开文件时启动 stdio LSP，用于跳转定义；`languageId` 默认取扩展名（`rs` 默认 `rust`）。可从后台任务查看启动状态。
- 在编辑器右键选择「格式化」。工具从 stdin 读取当前文本，向 stdout 输出完整 UTF-8 文本；参数中的 `{file}` 替换为文件路径。不要配置原地写入参数。成功后只更新编辑器，需手动保存。超时（15 秒）、失败或编辑期间内容变化时不应用结果。

## 数据与兼容性

沿用独立应用的数据目录和凭据存储，无需迁移；`GLINT_API_DB_PATH`、`GLINT_AGENT_DATA_DIR`、`GLINT_VAULT_DATA_DIR` 仍有效。密码箱由宿主创建单个 `VaultPage` 并注入两个模块；切换 API 工作区也复用此实例，保留解锁状态。独立运行的应用仍自行创建密码箱。

Glint Workbench 与 Glint API 共用 API 工作区的进程锁，因此同一 API 数据目录只允许一个程序运行。运行精简版时使用 `cargo run -p glint-workbench --no-default-features --features edition-api` 或将最后一项换成 `edition-agent`。

统一程序支持 `--mcp`、`--mcp-config` 和内部 `--plugin-worker` 协议，插件子进程和 MCP 自动启动可以使用当前可执行文件。API 独立程序的自动更新器不会在统一程序中启动，避免用 API 安装包覆盖整个工作台。

## 验证

```sh
cargo check -p glint-workbench -p glint-api -p glint-agent --all-targets
cargo test -p glint-api -p glint-agent hosting::tests
cargo test -p glint-workbench
```

## 伙伴与自主唤醒

会话页侧栏统一提供“按项目 / 按伙伴 / 按日期”分组。按伙伴时，同一伙伴在不同项目的会话汇集到其分组，尚无会话的伙伴仍保留入口；分组的“+”使用当前项目新建该伙伴会话，“设置”进入对应伙伴设定。分组方式随本地历史保存。

输入框底部的伙伴选择器，以及 `@`／“+”上下文面板的“伙伴”分组，都可以选择当前交流对象。新建空白会话直接绑定；已有消息、正在执行或已有排队请求的会话会另建会话并带上当前草稿与图片，保留原会话的身份。选择伙伴会消费光标处临时的 `@关键词`，不向提示词插入身份指令；伙伴记忆与工具上下文仍由实际会话绑定决定。切换历史会话会同步选择器，新会话沿用当前伙伴。

伙伴页采用独立伙伴列表与详情区，提供“近况 / 记忆 / 唤醒计划 / 设定”分页。近况页以真实关注点、目标和经历为主，右侧展示下一次唤醒与成长习惯；窄窗口自动将右栏排到下方。记忆页支持活跃、沉睡和固定筛选，展开后查看正文、来源与管理操作。唤醒页可暂停、恢复或进入日程编辑。

“设定”中可选择本地 PNG、JPEG、WebP 图片作为头像，也可使用符号。图片最多 20MB / 2500 万像素，导入时生成最长边 512 像素的 PNG，复制到 Agent 数据目录的 `partners.avatars/<伙伴ID>/`，数据库仅保存本地引用。选择后先预览，点击“保存设定”生效；支持更换图片及恢复默认，原图移动或删除不影响已保存的头像。

详情顶部的删除按钮会弹出二次确认，默认聚焦“取消”，支持 Escape 退出。确认后删除伙伴身份、个人记忆、成长证据、所属日程与本地头像，历史会话保留并解除绑定。运行中的任务或日程会阻止删除；旧的排队保存也不会恢复已删除的伙伴绑定。

侧栏的“伙伴”页可以创建空白伙伴。名字、头像符号和设定都可后补；选择伙伴开始会话后，身份随会话保存，新会话沿用上次选择的伙伴。专家可通过设定描述，多个伙伴可通过 `partner_list` 和 `subagent({partner_id, task})` 委派协作；被指派伙伴使用自己的身份和记忆，执行记录沿用子代理详情页。

记忆分为三种访问方式：每次请求携带身份、最近七天的经历、固定记忆和未完成事项；自动召回结合当前话题筛选活跃记忆；`memory_search` / `memory_read` 和伙伴页搜索可查找沉睡记忆。项目细节保留在项目内，跨项目携带抽象经历；各伙伴个人记忆隔离，共享的原有全局／项目记忆继续可读。伙伴页可查看正文和来源会话、固定记忆，或确认删除一段经历及其派生记忆和人格证据。删除聊天不自动删除已形成的伙伴记忆。

回复、失败及停止记录随会话保存时，在同一 SQLite 事务中写入经历队列。后台使用当前启用模型整理记忆、关注目标、承诺及人格候选；失败退避重试，重启后恢复过期租约。普通检索不强化记忆；有再次有效提及的证据才增强。人格候选需要至少三次不同会话的支持才进入常驻身份；名字可以由模型提出，在伙伴页采用。

伙伴列表顶部的“导入伙伴”选择 `.glint-partner.json` 迁移文件；伙伴标题旁的下载图标和“设定 → 迁移伙伴 → 导出伙伴”导出当前已保存的伙伴。迁移文件自带头像图片，无需另拷头像目录，包含各项目范围的记忆、强度、固定状态、人格证据、经历、目标和唤醒计划。原始会话记录、项目文件和账号凭据不包含在伙伴迁移文件中；记忆的原会话来源标识和项目路径保留。

导入始终新建伙伴并重建内部 ID 与证据关联，不覆盖同名伙伴。导入后的自主唤醒关闭、日程暂停，进行中的目标转为暂停；日程需检查项目路径并重新选择本机模型后再启用。头像、记忆和关系校验通过后才写入，失败回滚。导出前需保存未提交的设定；选择文件时取消不会修改伙伴。

“自主唤醒”默认关闭。开启后先在 15 分钟后安排一次回顾，由伙伴通过现有 `schedule_create` / `schedule_update` / `schedule_delete` 自行选择后续唤醒时间、目的及 `wake_mode`：

- `reflect`：读取项目和历史、整理自身记忆、安排后续唤醒。程序阻止写文件、运行命令、调用外部工具和委派。
- `work`：恢复伙伴身份、记忆、项目及模型，执行明确的任务，沿用输入框的工具审批模式。

开启自主唤醒授权伙伴管理自己的唤醒日程；不授予额外文件或外部工具权限。每个伙伴滚动 24 小时最多自主唤醒 3 次，两次至少间隔 15 分钟，最多保留 8 个待唤醒日程。关闭会禁用尚未运行的自主唤醒；已运行的任务通过会话停止。伙伴不能在自主唤醒中修改用户手动安排的日程。未开启自主唤醒时，仍可手动安排绑定伙伴的单次／每日／每周任务，或在伙伴页点选目标“开始推进”。日程页可查看所属伙伴并切换两种唤醒模式。

唤醒复用应用内调度器：应用关闭时不执行，不会唤醒电脑或启动已退出的应用；重新打开后补执行到期任务一次。执行中断记录失败，不自动重复执行。自动记忆整理会使用模型额度；真实模型效果需配置供应商后验证。

### 应用管理

从左侧工具栏的下载图标进入「应用管理」，或用命令面板搜索工具名。详见 [glint-app 的工具管理、代理和插件说明](../glint-app/README.md)。
