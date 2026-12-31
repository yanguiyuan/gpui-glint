use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-db",
    icon: Icon::Database,
    title: "数据库管理",
    keywords: "database db sql sqlite postgres mysql 数据库 查询 表",
    shortcut_slot: Some(4),
    route: (),
    saved_id: "db",
    order: 120,
    toggleable: true,
}];
