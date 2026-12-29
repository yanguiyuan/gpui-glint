use gpui_glint::components::Icon;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Category {
    Languages,
    PackagesBuild,
    Terminal,
    CloudOps,
    DesktopApps,
    EcosystemTools,
    Plugins,
    OtherInstalled,
}

impl Category {
    pub const SIDEBAR_CATEGORIES: &'static [Category] = &[
        Self::Languages,
        Self::PackagesBuild,
        Self::Terminal,
        Self::CloudOps,
        Self::DesktopApps,
        Self::EcosystemTools,
        Self::Plugins,
        Self::OtherInstalled,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Languages => "语言与运行时",
            Self::PackagesBuild => "包管理与构建",
            Self::Terminal => "终端与效率",
            Self::CloudOps => "云原生与运维",
            Self::DesktopApps => "桌面应用",
            Self::EcosystemTools => "生态工具",
            Self::Plugins => "插件扩展",
            Self::OtherInstalled => "其他已安装",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Languages => Icon::Code,
            Self::PackagesBuild => Icon::Box,
            Self::Terminal => Icon::Shell,
            Self::CloudOps => Icon::Globe,
            Self::DesktopApps => Icon::Folders,
            Self::EcosystemTools => Icon::Sparkles,
            Self::Plugins => Icon::Puzzle,
            Self::OtherInstalled => Icon::List,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tool {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: Category,
    pub homepage: Option<String>,
    pub executable: Option<String>,
    pub plugin: Option<String>,
    pub winget: Option<String>,
    pub brew: Option<String>,
    pub is_cask: bool,
    pub is_extra: bool,
}

// (mise short name, display name, executable, Homebrew formula, WinGet ID, category, description, homepage)
#[rustfmt::skip]
pub(crate) const BUILTINS: &[(&str, &str, &str, &str, &str, Category, &str, &str)] = &[
    ("python", "Python", "python3", "python", "Python.Python.3.14", Category::Languages, "通用高级编程语言与数据科学运行时", "https://www.python.org"),
    ("go", "Go", "go", "go", "GoLang.Go", Category::Languages, "高效并发的编译型系统与云原生语言", "https://go.dev"),
    ("rust", "Rust", "rustc", "rust", "Rustlang.Rustup", Category::Languages, "内存安全的高性能系统编程语言", "https://www.rust-lang.org"),
    ("node", "Node.js", "node", "node", "OpenJS.NodeJS.LTS", Category::Languages, "基于 V8 的 JavaScript 服务端运行时", "https://nodejs.org"),
    ("bun", "Bun", "bun", "", "Oven-sh.Bun", Category::Languages, "极速一体化 JavaScript/TypeScript 运行时", "https://bun.sh"),
    ("java", "Java", "java", "openjdk", "EclipseAdoptium.Temurin.21.JDK", Category::Languages, "OpenJDK 跨平台企业级虚拟机与工具链", "https://adoptium.net"),
    ("dotnet", ".NET SDK", "dotnet", "dotnet", "Microsoft.DotNet.SDK.10", Category::Languages, "微软跨平台应用与云服务开发工具包", "https://dotnet.microsoft.com"),
    ("zig", "Zig", "zig", "zig", "zig.zig", Category::Languages, "注重简洁与性能的现代系统编程语言", "https://ziglang.org"),
    ("uv", "uv", "uv", "uv", "astral-sh.uv", Category::PackagesBuild, "极速 Python 包与虚拟环境管理器", "https://docs.astral.sh/uv"),
    ("pnpm", "pnpm", "pnpm", "pnpm", "pnpm.pnpm", Category::PackagesBuild, "高效省盘的 Node.js 包管理器", "https://pnpm.io"),
    ("yarn", "Yarn", "yarn", "yarn", "Yarn.Yarn", Category::PackagesBuild, "可靠的 JavaScript 依赖与工作区管理器", "https://yarnpkg.com"),
    ("git", "Git", "git", "git", "Git.Git", Category::Terminal, "分布式版本控制系统", "https://git-scm.com"),
    ("gh", "GitHub CLI", "gh", "gh", "GitHub.cli", Category::Terminal, "在终端中管理 GitHub PR、Issue 与仓库", "https://cli.github.com"),
    ("git-lfs", "Git LFS", "git-lfs", "git-lfs", "GitHub.GitLFS", Category::Terminal, "Git 大文件存储扩展", "https://git-lfs.com"),
    ("lazygit", "Lazygit", "lazygit", "lazygit", "JesseDuffield.lazygit", Category::Terminal, "直观高效的 Git 终端交互界面", "https://github.com/jesseduffield/lazygit"),
    ("jq", "jq", "jq", "jq", "jqlang.jq", Category::Terminal, "轻量级命令行 JSON 查询与处理工具", "https://jqlang.github.io/jq"),
    ("yq", "yq", "yq", "yq", "MikeFarah.yq", Category::Terminal, "命令行 YAML/JSON/XML 处理工具", "https://mikefarah.gitbook.io/yq"),
    ("ripgrep", "ripgrep", "rg", "ripgrep", "BurntSushi.ripgrep.MSVC", Category::Terminal, "极速递归文本搜索工具", "https://github.com/BurntSushi/ripgrep"),
    ("fd", "fd", "fd", "fd", "sharkdp.fd", Category::Terminal, "简洁快速的 find 替代文件搜索工具", "https://github.com/sharkdp/fd"),
    ("fzf", "fzf", "fzf", "fzf", "junegunn.fzf", Category::Terminal, "通用命令行模糊查找器", "https://github.com/junegunn/fzf"),
    ("bat", "bat", "bat", "bat", "sharkdp.bat", Category::Terminal, "带语法高亮与 Git 标记的 cat 增强工具", "https://github.com/sharkdp/bat"),
    ("eza", "eza", "eza", "eza", "eza-community.eza", Category::Terminal, "现代化的 ls 文件列表替代工具", "https://eza.rocks"),
    ("zoxide", "zoxide", "zoxide", "zoxide", "ajeetdsouza.zoxide", Category::Terminal, "智能记忆目录跳转工具", "https://github.com/ajeetdsouza/zoxide"),
    ("starship", "Starship", "starship", "starship", "Starship.Starship", Category::Terminal, "快速可定制的跨 Shell 提示符", "https://starship.rs"),
    ("neovim", "Neovim", "nvim", "neovim", "Neovim.Neovim", Category::Terminal, "高度可扩展的现代 Vim 编辑器", "https://neovim.io"),
    ("cmake", "CMake", "cmake", "cmake", "Kitware.CMake", Category::PackagesBuild, "跨平台 C/C++ 构建系统生成器", "https://cmake.org"),
    ("ninja", "Ninja", "ninja", "ninja", "Ninja-build.Ninja", Category::PackagesBuild, "专注速度的小型底层构建系统", "https://ninja-build.org"),
    ("just", "just", "just", "just", "Casey.Just", Category::PackagesBuild, "简洁现代的项目命令运行器", "https://just.systems"),
    ("shellcheck", "ShellCheck", "shellcheck", "shellcheck", "koalaman.shellcheck", Category::PackagesBuild, "Shell 脚本静态分析与纠错工具", "https://www.shellcheck.net"),
    ("golangci-lint", "golangci-lint", "golangci-lint", "golangci-lint", "GolangCI.golangci-lint", Category::PackagesBuild, "Go 静态代码分析与聚合 Linter 工具", "https://golangci-lint.run"),
    ("ast-grep", "ast-grep", "sg", "ast-grep", "ast-grep.ast-grep", Category::PackagesBuild, "基于语法树（AST）的高性能结构化代码搜索与检查工具", "https://ast-grep.github.io"),
    ("semgrep", "Semgrep", "semgrep", "semgrep", "", Category::PackagesBuild, "多语言语义静态代码分析与安全扫描工具", "https://semgrep.dev"),
    ("sqlite", "SQLite", "sqlite3", "sqlite", "SQLite.SQLite", Category::Terminal, "轻量级嵌入式关系型数据库 CLI", "https://www.sqlite.org"),
    ("kubectl", "kubectl", "kubectl", "kubernetes-cli", "Kubernetes.kubectl", Category::CloudOps, "Kubernetes 集群命令行管理工具", "https://kubernetes.io/docs/reference/kubectl"),
    ("helm", "Helm", "helm", "helm", "Helm.Helm", Category::CloudOps, "Kubernetes 应用包管理器", "https://helm.sh"),
    ("k9s", "K9s", "k9s", "k9s", "Derailed.k9s", Category::CloudOps, "Kubernetes 实时终端监控与管理界面", "https://k9scli.io"),
    ("terraform", "Terraform", "terraform", "", "Hashicorp.Terraform", Category::CloudOps, "声明式基础设施即代码编排工具", "https://www.terraform.io"),
];

pub(crate) fn windows_packages(tool: &Tool) -> Vec<String> {
    let aliases: &[&str] = match tool.id.as_str() {
        "node" => &["OpenJS.NodeJS"],
        "python" => &[
            "Python.Python.3.10",
            "Python.Python.3.11",
            "Python.Python.3.12",
            "Python.Python.3.13",
            "Python.Python.3.15",
        ],
        _ => &[],
    };
    tool.winget
        .as_deref()
        .into_iter()
        .chain(aliases.iter().copied())
        .map(String::from)
        .collect()
}

pub(crate) fn catalog(plugins: Vec<crate::ManagedApp>) -> Vec<Tool> {
    let mut result: Vec<_> = BUILTINS
        .iter()
        .map(|&(id, name, exe, brew, winget, category, desc, homepage)| Tool {
            id: id.into(),
            name: name.into(),
            description: desc.into(),
            category,
            homepage: Some(homepage.into()),
            executable: Some(exe.into()),
            plugin: None,
            brew: (!brew.is_empty()).then_some(brew.into()),
            winget: (!winget.is_empty()).then_some(winget.into()),
            is_cask: false,
            is_extra: false,
        })
        .collect();
    for plugin in plugins {
        if !result.iter().any(|app| {
            app.id == plugin.tool
                || plugin.winget.as_ref().is_some_and(|id| {
                    windows_packages(app)
                        .iter()
                        .any(|p| p.eq_ignore_ascii_case(id))
                })
        }) {
            result.push(Tool {
                id: plugin.tool,
                name: plugin.title,
                description: format!("由插件 {} 提供的受管工具", plugin.plugin_id),
                category: Category::Plugins,
                homepage: None,
                executable: None,
                plugin: Some(plugin.plugin_id),
                brew: None,
                winget: plugin.winget,
                is_cask: false,
                is_extra: false,
            });
        }
    }
    result
}

pub(crate) fn tool_icon(tool: &Tool) -> Icon {
    if tool.is_cask {
        return Icon::Folders;
    }
    if tool.plugin.is_some() {
        return Icon::Puzzle;
    }
    if tool.category == Category::EcosystemTools {
        return if tool.id.starts_with("cargo:") {
            Icon::Rust
        } else if tool.id.starts_with("go:") {
            Icon::Go
        } else if tool.id.starts_with("npm:") || tool.id.starts_with("pnpm:") {
            Icon::JavaScript
        } else if tool.id.starts_with("bun:") {
            Icon::Shell
        } else if tool.id.starts_with("uv:") || tool.id.starts_with("pipx:") {
            Icon::Python
        } else if tool.id.starts_with("scoop:") {
            Icon::Box
        } else if tool.id.starts_with("flatpak:") {
            Icon::Folders
        } else if tool.id.starts_with("mas:") {
            Icon::Seal
        } else {
            Icon::Sparkles
        };
    }
    match tool.id.as_str() {
        "python" => Icon::Python,
        "go" | "golangci-lint" => Icon::Go,
        "rust" => Icon::Rust,
        "ast-grep" | "semgrep" | "shellcheck" => Icon::Shield,
        "node" | "deno" => Icon::JavaScript,
        "bun" => Icon::Shell,
        "java" => Icon::Java,
        "git" | "git-lfs" | "lazygit" | "gh" => Icon::GitBranch,
        "sqlite" => Icon::Database,
        "fd" | "ripgrep" | "fzf" => Icon::Search,
        "yarn" | "pnpm" | "uv" | "helm" => Icon::Box,
        "zig" | "neovim" | "dotnet" => Icon::Code,
        "kubectl" | "k9s" | "terraform" => Icon::Globe,
        _ if tool.is_extra => Icon::Box,
        _ => Icon::Shell,
    }
}
