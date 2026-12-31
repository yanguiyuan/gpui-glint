use glint_platform::NavEntry;
use gpui_glint::components::Icon;

pub const NAVIGATION: &[NavEntry<()>] = &[NavEntry {
    id: "nav-req",
    icon: Icon::ClipboardCheck,
    title: "需求管理",
    keywords: "requirements issues tasks specs 需求 任务 工单",
    shortcut_slot: Some(6),
    route: (),
    saved_id: "requirements",
    order: 140,
    toggleable: true,
}];
