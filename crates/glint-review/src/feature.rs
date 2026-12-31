use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-review",
    icon: Icon::Shield,
    title: "代码审查",
    keywords: "code review cr lint rules diff audit 代码审查 规则 检视",
    shortcut_slot: None,
    route: (),
    saved_id: "review",
    order: 150,
    toggleable: true,
}];
