use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-markdown",
    icon: Icon::Markdown,
    title: "Markdown 文档",
    keywords: "markdown md docs notes editor 文档 笔记 编辑器",
    shortcut_slot: Some(5),
    route: (),
    saved_id: "markdown",
    order: 130,
    toggleable: true,
}];
