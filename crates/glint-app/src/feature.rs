use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-apps",
    icon: Icon::Download,
    title: "应用管理",
    keywords: "apps tools xcode 命令行工具 mise winget homebrew python go rust nodejs bun java dotnet zig uv pnpm yarn git gh git-lfs lazygit jq yq ripgrep fd fzf bat eza zoxide starship neovim cmake ninja just shellcheck sqlite kubectl helm k9s terraform 应用 工具 安装 更新 卸载",
    shortcut_slot: None,
    route: (),
    saved_id: "apps",
    order: 170,
    toggleable: true,
}];
