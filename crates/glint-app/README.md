# glint-app

应用管理页面通过 `Applications::new` 接收工作台外壳、主题和已启用的 `ManagedApp` 列表。宿主可调用 `sync_plugins` 同步插件、`set_theme` 切换主题、`set_workspace_root` 关联活跃项目目录，以及通过 `background_tasks` / `focus_background_task` 接入工作台全局后台任务菜单。运行 `cargo test -p glint-app` 可单独验证应用管理。

## 应用管理

从左侧工具栏的下载图标进入「应用管理」，或用命令面板搜索工具名。界面采用响应式三栏布局：宽屏下显示左侧导航与分类栏、中间工具列表以及按需展开的右侧详情面板；窄屏或分屏模式下自动收起侧栏并将详情转为弹窗。

### 核心能力

- **全生态软件包源**：
  - 核心源：`mise` 全局工具、`Homebrew` Formula（使用 `brew leaves` 过滤传递依赖库）、`Homebrew Cask` 桌面应用、`WinGet`（Windows）。
  - 跨平台开源源：`Scoop`（Windows，零子进程扫描 `~/scoop/apps/*/current/manifest.json`）、`Flatpak / Flathub`（Linux）、`Mac App Store (mas)`（macOS）。
  - 语言生态源：自动扫描 `npm` 全局、`pnpm` 全局、`Bun` 全局、`Cargo`（`~/.cargo/.crates2.json`）、`uv tool`、`pipx` 以及 `Go`（`$GOBIN` / `$GOPATH/bin` / `~/go/bin`），支持查看版本、安装、更新与卸载（Go 二进制仅允许删除对应 Go 二进制目录内的文件）。
  - 搜索时实时匹配 `mise registry`，支持按需发起 `Homebrew`（formula/cask）在线搜索，并提供已检测生态源（`npm` / `pnpm` / `Bun` / `Cargo` / `uv` / `pipx`）的快捷安装入口。
- **开源应用商店与软件源管理**：
  - **精选开源应用商店**：内置 46 款热门开源应用（开发工具、浏览器、效率工具、媒体与创作、通讯协作、系统与网络），支持跨平台包 ID 自动映射（`Cask` / `WinGet` / `Scoop` / `Flatpak`）与本地已安装状态联动。
  - **Homebrew 全量商店目录源**（类似 Applite / Cork）：通过 `formulae.brew.sh/api/cask.json`、`formula.json` 及 30 天安装排行 `analytics/cask-install/30d.json` 并行同步并缓存到本地（`~/.cache/glint/app-store/homebrew-index.json`），离线秒搜全量 Cask/Formula 并通过 `gpui::list` 虚拟列表流畅滚动。
  - **第三方源与自定义订阅**：「软件源管理」视图支持管理 `Homebrew Tap`（严格校验 `owner/repo` 格式）、一键添加 `Scoop extras` / `Flathub`，以及订阅 `https://` / `http://` / `file://` 自定义 JSON 应用清单（提供一键复制模板）。
- **高性能扫描与渲染**：
  - 单次 `PATH` 索引（`PathIndex`）取代重复 `stat()` 调用。
  - 生态工具优先通过文件系统元数据直接解析，避免频繁拉起 `node`/`npm`/`cargo`/`uv` 子进程。
  - `mise`、`Homebrew`（含 formula/cask/leaves）、生态工具及系统版本通过 `std::thread::scope` 并行扫描；`mise registry` 在会话内缓存。
  - 联网更新检查、远端版本获取与在线搜索复用轻量 `ManagerPaths` 快照，不再重复执行全量 `Inventory::scan()`；更新检查跨 `mise` / `brew` / `npm` / `WinGet` 并行执行。
  - 渲染层使用派生 `CatalogCache`、`registry_search_cache` 和基于 `gpui::list` 的**不等高虚拟列表**（配套 `Scrollbar::vertical_list`），视口外行不参与布局和渲染，无分页截断；仅在数据或筛选条件变化时重建列表项。
- **状态分层与筛选排序**：侧栏提供「全部工具」「已安装」「可更新」「桌面应用」「生态工具」「其他已安装」及分类视图，主区域动态生成来源胶囊筛选与排序切换（默认 / 已安装优先 / 名称）。
- **可更新检测与批量更新**：首次扫描完成后自动在后台并行检查 `mise outdated --json`、`brew outdated --json=v2`（含 cask）、`npm outdated -g --json` 及 Windows 下的 `winget upgrade`，支持「全部更新 (N)」。
- **多版本管理与来源切换**：未安装且支持多管理器的工具可在详情面板切换安装来源（如 `mise` / `Homebrew`）。支持扫描 `mise ls --json` 展示本地其他已安装版本，并可通过 `mise ls-remote` 获取远端可用版本进行指定版本安装。
- **Homebrew 旧版提示与清理**：多版本 formula（如 `sqlite 3.54.1 3.55.0`）区分当前生效版本并标注残留旧版本数，支持在详情面板单包清理旧版。
- **环境诊断与缓存维护**：「环境诊断」视图汇总核心及语言生态管理器状态与包数量、`mise shims` 激活状态、PATH 冲突检测、系统代理检测、macOS Xcode 与 Command Line Tools 版本入口，以及 `brew cleanup`、`mise prune -y`、`mise cache clear` 一键清理。
- **项目工具链联动**：「项目工具链」视图自动识别当前活跃项目目录下的 `mise.toml`、`.mise.toml`、`.tool-versions`、`rust-toolchain.toml`、`.nvmrc`、`.node-version`、`.python-version` 与 `package.json`，比对本机安装状态并支持单工具安装或执行 `mise install` 同步。
- **环境快照导出与导入**：支持导出当前 `mise.toml` 与 `Brewfile` 到剪贴板，也支持粘贴/输入 `mise.toml`、`.tool-versions` 或 `Brewfile` 内容批量生成安装任务。
- **弹窗确认与任务抽屉**：所有变更均通过居中弹窗展示准确命令预览与风险提示。底部任务栏可展开/收起及调整高度，支持显示代理与耗时、立即取消运行中任务（不因后台子进程占着管道而卡死）、重试失败/取消任务、复制日志以及一键清理已完成任务。

### 跨平台与代理

- Windows 优先使用 [WinGet](https://learn.microsoft.com/zh-cn/windows/package-manager/winget/)，也能管理 mise 全局工具及语言生态源。默认安装 Node.js LTS、Python 3.14 和 Temurin 21；已有的 Node.js 常规版和 Python 3.10 至 3.15 分别管理。
- 其他系统新安装优先使用 [mise](https://mise.jdx.dev/getting-started.html)，也可在详情面板切换为 Homebrew。
- macOS 和 Windows 上每次执行操作或联网检查时会重新读取代理设置。进程已有的 HTTP、HTTPS 或 ALL_PROXY 环境变量优先，否则使用系统静态 HTTP、HTTPS 和 SOCKS 代理。已有的 NO_PROXY 优先保留。WinGet 仅对不带凭据的 HTTP 代理附加 `--proxy` 参数。暂不解析 PAC 脚本。

## 通过插件添加工具

在「插件管理」中导入并启用 [Deno 示例目录](../../examples/plugins/managed-deno)。页面会自动添加 Deno。停用插件只会隐藏入口，保留已安装的工具。

在插件的 `glint-plugin.json` 中向 `contributions` 添加以下声明。工具名使用 `mise registry` 列出的短名，可选的 `winget` 字段指定 Windows 包 ID，例如 `DenoLand.Deno`。省略时继续使用 mise。宿主会校验并生成命令。插件不能提供脚本、命令行参数或自定义下载地址。同名工具保留最先注册的条目，内置工具优先。

```json
{
  "id": "deno",
  "kind": "app.managed",
  "title": "Deno",
  "data": { "tool": "deno", "winget": "DenoLand.Deno" }
}
```
