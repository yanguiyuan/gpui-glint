//! API pages exposed to the desktop host. The host owns the shared plugin manager.
use crate::Page;
use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<Page>] = &[
    NavEntry {
        id: "nav-api",
        icon: Icon::Send,
        title: "API 请求",
        keywords: "api http rest request websocket postman 接口 请求 调试",
        shortcut_slot: Some(3),
        route: Page::Requests,
        saved_id: "api:requests",
        order: 70,
        toggleable: true,
    },
    NavEntry {
        id: "nav-environments",
        icon: Icon::Globe,
        title: "环境变量",
        keywords: "env environment variables 环境变量 变量 配置",
        shortcut_slot: None,
        route: Page::Environments,
        saved_id: "api:environments",
        order: 80,
        toggleable: true,
    },
    NavEntry {
        id: "nav-proxies",
        icon: Icon::Shuffle,
        title: "代理管理",
        keywords: "proxy mock capture network 代理 抓包 网络",
        shortcut_slot: None,
        route: Page::Proxies,
        saved_id: "api:proxies",
        order: 90,
        toggleable: true,
    },
    NavEntry {
        id: "nav-history",
        icon: Icon::Clock,
        title: "请求历史",
        keywords: "history log requests 历史 请求记录",
        shortcut_slot: None,
        route: Page::History,
        saved_id: "api:history",
        order: 100,
        toggleable: true,
    },
    NavEntry {
        id: "nav-mcp",
        icon: Icon::Workflow,
        title: "MCP 调用历史",
        keywords: "mcp tools audit history 调用 历史 工具",
        shortcut_slot: None,
        route: Page::Mcp,
        saved_id: "api:mcp",
        order: 110,
        toggleable: true,
    },
    NavEntry {
        id: "nav-vault",
        icon: Icon::Key,
        title: "密码箱",
        keywords: "vault password secrets credentials 密码箱 密钥 凭据",
        shortcut_slot: Some(8),
        route: Page::Vault,
        saved_id: "api:vault",
        order: 180,
        toggleable: true,
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_routes_keep_saved_workspace_ids_and_shortcuts() {
        let pages = NAVIGATION
            .iter()
            .map(|entry| (entry.route, entry.saved_id, entry.shortcut_slot))
            .collect::<Vec<_>>();
        assert_eq!(
            pages,
            [
                (Page::Requests, "api:requests", Some(3)),
                (Page::Environments, "api:environments", None),
                (Page::Proxies, "api:proxies", None),
                (Page::History, "api:history", None),
                (Page::Mcp, "api:mcp", None),
                (Page::Vault, "api:vault", Some(8)),
            ]
        );
        assert!(
            NAVIGATION
                .windows(2)
                .all(|pair| pair[0].order < pair[1].order)
        );
    }
}
