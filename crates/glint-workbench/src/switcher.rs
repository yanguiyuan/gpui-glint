use crate::navigation::{NAV_ENTRIES, NavGroup, Route, entry_for_route};
use gpui::{AnyElement, Context, Entity, MouseButton, deferred, div, prelude::*, px, rgb, rgba};
use gpui_glint::{
    components::{CommandItem, CommandPalette, Icon},
    theme::ThemePreset,
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitcherCommand {
    Navigate(Route),
    ToggleSplit,
    SwapSplitPanes,
    NavBack,
    NavForward,
    OpenProjectsWithAgent,
    PopoutCurrent,
    ToggleGitLog,
    ToggleTerminal,
    ToggleTheme,
    ToggleRailCustomizer,
    ResetRailVisibility,
}

const CMD_TOGGLE_SPLIT: &str = "cmd:toggle-split";
const CMD_SWAP_SPLIT: &str = "cmd:swap-split";
const CMD_NAV_BACK: &str = "cmd:nav-back";
const CMD_NAV_FORWARD: &str = "cmd:nav-forward";
const CMD_PROJECTS_WITH_AGENT: &str = "cmd:projects-with-agent";
const CMD_POPOUT_CURRENT: &str = "cmd:popout-current";
const CMD_TOGGLE_GIT_LOG: &str = "cmd:toggle-git-log";
const CMD_TOGGLE_TERMINAL: &str = "cmd:toggle-terminal";
const CMD_TOGGLE_THEME: &str = "cmd:toggle-theme";
const CMD_CUSTOMIZE_RAIL: &str = "cmd:customize-rail";
const CMD_RESET_RAIL: &str = "cmd:reset-rail";

pub fn platform_shortcut_label(slot: u8) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{slot}")
    } else {
        format!("Ctrl+{slot}")
    }
}

pub fn switcher_shortcut_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘⇧P"
    } else {
        "Ctrl+Shift+P"
    }
}

pub fn split_shortcut_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘⌥\\"
    } else {
        "Ctrl+Alt+\\"
    }
}

pub fn create_palette(
    theme: ThemePreset,
    cx: &mut Context<super::Workbench>,
) -> Entity<CommandPalette> {
    let mut items = Vec::with_capacity(NAV_ENTRIES.len() + 11);
    for entry in NAV_ENTRIES {
        let (group_label, category) = match entry.group {
            NavGroup::Agent => ("Agent", "导航"),
            NavGroup::Api => ("API 工作台", "导航"),
            NavGroup::Tools => ("工具与资源", "工具"),
            NavGroup::Footer => ("系统", "操作"),
        };
        let mut item = CommandItem::new(entry.id, entry.title)
            .group(group_label)
            .category(category)
            .keywords(entry.keywords)
            .icon(entry.icon);
        if let Some(slot) = entry.shortcut_slot {
            item = item.shortcut(platform_shortcut_label(slot));
        }
        items.push(item);
    }

    items.extend([
        CommandItem::new(CMD_TOGGLE_SPLIT, "开关左右分屏对照")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("split side by side dual pane 分屏 并排 对照 双栏")
            .shortcut(split_shortcut_hint())
            .icon(Icon::Sidebar),
        CommandItem::new(CMD_SWAP_SPLIT, "交换左右分屏内容")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("swap flip split panes 交换 左右 分屏")
            .icon(Icon::Shuffle),
        CommandItem::new(CMD_PROJECTS_WITH_AGENT, "项目 + Agent 同屏协作")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("project agent chat side by side 项目 对话 同屏 协作")
            .icon(Icon::Box),
        CommandItem::new(CMD_POPOUT_CURRENT, "将当前模块弹出到独立窗口")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("popout detach window multi monitor 独立 窗口 弹出 多屏")
            .icon(Icon::External),
        CommandItem::new(CMD_NAV_BACK, "返回上一页面")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("back previous history 返回 后退 上一页")
            .shortcut(if cfg!(target_os = "macos") {
                "⌘["
            } else {
                "Ctrl+["
            })
            .icon(Icon::ArrowLeft),
        CommandItem::new(CMD_NAV_FORWARD, "前进到下一页面")
            .group("多上下文与窗口")
            .category("操作")
            .keywords("forward next history 前进 下一页")
            .shortcut(if cfg!(target_os = "macos") {
                "⌘]"
            } else {
                "Ctrl+]"
            })
            .icon(Icon::ArrowRight),
        CommandItem::new(CMD_TOGGLE_GIT_LOG, "切换底部 Git 日志")
            .group("工作台操作")
            .category("操作")
            .keywords("git log graph branch history 提交 日志")
            .icon(Icon::GitBranch),
        CommandItem::new(CMD_TOGGLE_TERMINAL, "切换项目终端")
            .group("工作台操作")
            .category("操作")
            .keywords("terminal shell console bash zsh 终端 命令行")
            .icon(Icon::Shell),
        CommandItem::new(CMD_TOGGLE_THEME, "切换明暗主题")
            .group("工作台操作")
            .category("操作")
            .keywords("theme dark light appearance 主题 浅色 深色 暗黑")
            .icon(Icon::HalfCircle),
        CommandItem::new(CMD_CUSTOMIZE_RAIL, "自定义侧栏模块")
            .group("工作台操作")
            .category("操作")
            .keywords("sidebar rail customize hide show modules 侧栏 自定义 显示 隐藏")
            .icon(Icon::Filter),
        CommandItem::new(CMD_RESET_RAIL, "恢复全部侧栏模块")
            .group("工作台操作")
            .category("操作")
            .keywords("reset restore sidebar rail 恢复 重置 侧栏")
            .icon(Icon::Refresh),
    ]);

    cx.new(|cx| {
        let mut palette =
            CommandPalette::with_placeholder(items, "跳转工作区或执行工作台命令…", cx)
                .theme(theme);
        palette.set_categories(["全部", "导航", "工具", "操作"].map(Into::into), cx);
        palette
    })
}

pub fn resolve_command(id: &str) -> Option<SwitcherCommand> {
    match id {
        CMD_TOGGLE_SPLIT => Some(SwitcherCommand::ToggleSplit),
        CMD_SWAP_SPLIT => Some(SwitcherCommand::SwapSplitPanes),
        CMD_NAV_BACK => Some(SwitcherCommand::NavBack),
        CMD_NAV_FORWARD => Some(SwitcherCommand::NavForward),
        CMD_PROJECTS_WITH_AGENT => Some(SwitcherCommand::OpenProjectsWithAgent),
        CMD_POPOUT_CURRENT => Some(SwitcherCommand::PopoutCurrent),
        CMD_TOGGLE_GIT_LOG => Some(SwitcherCommand::ToggleGitLog),
        CMD_TOGGLE_TERMINAL => Some(SwitcherCommand::ToggleTerminal),
        CMD_TOGGLE_THEME => Some(SwitcherCommand::ToggleTheme),
        CMD_CUSTOMIZE_RAIL => Some(SwitcherCommand::ToggleRailCustomizer),
        CMD_RESET_RAIL => Some(SwitcherCommand::ResetRailVisibility),
        _ => NAV_ENTRIES
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| SwitcherCommand::Navigate(entry.route)),
    }
}

pub fn render_secondary_picker_menu(
    primary_route: Route,
    current_secondary: Route,
    position: gpui::Point<gpui::Pixels>,
    theme: ThemePreset,
    cx: &mut Context<super::Workbench>,
) -> AnyElement {
    let p = theme.palette();
    let entries: Vec<_> = NAV_ENTRIES
        .iter()
        .filter(|e| {
            e.route.module() != primary_route.module()
                || matches!(
                    (primary_route, e.route),
                    (
                        Route::Agent(glint_agent::Page::Chat),
                        Route::Agent(glint_agent::Page::Projects)
                    ) | (
                        Route::Agent(glint_agent::Page::Projects),
                        Route::Agent(glint_agent::Page::Chat)
                    )
                )
        })
        .collect();

    let menu = div()
        .id("secondary-picker-menu")
        .w(px(220.))
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface))
        .shadow_lg()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(10.))
                .py(px(6.))
                .border_b_1()
                .border_color(rgb(p.border))
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.text_muted))
                .child("切换副屏模块"),
        )
        .child(
            div()
                .id("secondary-picker-list")
                .max_h(px(340.))
                .overflow_y_scroll()
                .p(px(5.))
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(entries.into_iter().map(|entry| {
                    let active = entry.route == current_secondary;
                    let target = entry.route;
                    div()
                        .id(gpui::ElementId::Name(format!("sec-pick-{}", entry.id).into()))
                        .px(px(8.))
                        .py(px(5.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .cursor_pointer()
                        .when(active, |row| row.bg(rgb(p.accent_tint)))
                        .when(!active, |row| row.hover(|s| s.bg(rgb(p.surface_subtle))))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .min_w_0()
                                .child(
                                    entry
                                        .icon
                                        .render(13.)
                                        .text_color(rgb(if active { p.accent } else { p.text_muted })),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(if active { p.accent } else { p.text }))
                                        .truncate()
                                        .child(entry.title),
                                ),
                        )
                        .when(active, |row| {
                            row.child(Icon::Check.render(11.).text_color(rgb(p.accent)))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.close_secondary_picker(cx);
                            this.open_in_split(target, window, cx);
                        }))
                })),
        );

    deferred(
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(rgba(0x00000008))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_secondary_picker(cx);
                }),
            )
            .child(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            ),
    )
    .with_priority(96)
    .into_any_element()
}

pub fn render_rail_context_menu(
    route: Route,
    position: gpui::Point<gpui::Pixels>,
    is_popped: bool,
    theme: ThemePreset,
    cx: &mut Context<super::Workbench>,
) -> AnyElement {
    let p = theme.palette();
    let entry = entry_for_route(route);
    let menu_item = |id: &'static str, icon: Icon, label: &'static str, hint: Option<&'static str>| {
        div()
            .id(id)
            .px(px(10.))
            .py(px(6.))
            .rounded(px(6.))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(p.surface_subtle)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon.render(13.).text_color(rgb(p.text_muted)))
                    .child(div().text_size(px(12.)).text_color(rgb(p.text)).child(label)),
            )
            .when_some(hint, |row, hint| {
                row.child(
                    div()
                        .text_size(px(10.))
                        .text_color(rgb(p.text_muted))
                        .child(hint),
                )
            })
    };

    let menu = div()
        .id("rail-context-menu")
        .w(px(236.))
        .p(px(5.))
        .rounded(px(10.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.surface))
        .shadow_lg()
        .flex()
        .flex_col()
        .gap(px(2.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            div()
                .px(px(10.))
                .py(px(5.))
                .border_b_1()
                .border_color(rgb(p.border))
                .mb(px(2.))
                .flex()
                .items_center()
                .gap_2()
                .child(entry.icon.render(12.).text_color(rgb(p.text_muted)))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text_muted))
                        .child(entry.title),
                ),
        )
        .child(
            menu_item("rail-ctx-open", Icon::ArrowLeft, "在主窗口打开", None).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.close_rail_menu(cx);
                    this.dispatch(crate::navigation::Action::Navigate(route), window, cx);
                }),
            ),
        )
        .child(
            menu_item(
                "rail-ctx-split",
                Icon::Sidebar,
                "在右侧分屏打开",
                Some(if cfg!(target_os = "macos") {
                    "⌥点击"
                } else {
                    "Alt+点击"
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.close_rail_menu(cx);
                this.open_in_split(route, window, cx);
            })),
        )
        .when(!is_popped, |col| {
            col.child(
                menu_item("rail-ctx-popout", Icon::External, "在新窗口中打开", None).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.close_rail_menu(cx);
                        this.popout_route(route, window, cx);
                    }),
                ),
            )
        })
        .when(is_popped, |col| {
            col.child(
                menu_item("rail-ctx-focus-popout", Icon::External, "置前独立窗口", None).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.close_rail_menu(cx);
                        this.focus_popout(route.module(), cx);
                    }),
                ),
            )
            .child(
                menu_item("rail-ctx-recall-popout", Icon::Collapse, "收回主窗口", None).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.close_rail_menu(cx);
                        this.recall_popout(route.module(), Some(window), cx);
                    }),
                ),
            )
        });

    deferred(
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(rgba(0x00000008))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_rail_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.close_rail_menu(cx);
                }),
            )
            .child(
                gpui::anchored()
                    .position(position)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu),
            ),
    )
    .with_priority(96)
    .into_any_element()
}

pub fn render_rail_customizer(
    hidden_ids: &HashSet<String>,
    theme: ThemePreset,
    cx: &mut Context<super::Workbench>,
) -> AnyElement {
    let p = theme.palette();
    let has_hidden = !hidden_ids.is_empty();
    let sections = [
        (
            "Agent",
            NAV_ENTRIES
                .iter()
                .filter(|e| e.toggleable && e.group == NavGroup::Agent)
                .collect::<Vec<_>>(),
        ),
        (
            "API",
            NAV_ENTRIES
                .iter()
                .filter(|e| e.toggleable && e.group == NavGroup::Api)
                .collect::<Vec<_>>(),
        ),
        (
            "工具与管理",
            NAV_ENTRIES
                .iter()
                .filter(|e| e.toggleable && matches!(e.group, NavGroup::Tools | NavGroup::Footer))
                .collect::<Vec<_>>(),
        ),
    ];

    let panel = div()
        .id("rail-customizer-panel")
        .absolute()
        .left(px(54.))
        .bottom(px(12.))
        .w(px(256.))
        .rounded(px(12.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .shadow_lg()
        .flex()
        .flex_col()
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .px(px(12.))
                .py(px(10.))
                .flex()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(rgb(p.border))
                .child(
                    div()
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child("自定义侧栏模块"),
                )
                .when(has_hidden, |header| {
                    header.child(
                        div()
                            .id("rail-customizer-reset")
                            .text_size(px(11.))
                            .text_color(rgb(p.accent))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.8))
                            .child("恢复全部")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reset_rail_visibility(cx);
                            })),
                    )
                }),
        )
        .child(
            div()
                .id("rail-customizer-list")
                .max_h(px(380.))
                .overflow_y_scroll()
                .p(px(6.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .children(sections.into_iter().filter(|(_, list)| !list.is_empty()).map(
                    |(section_title, entries)| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .px(px(8.))
                                    .pt(px(4.))
                                    .pb(px(2.))
                                    .text_size(px(10.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(p.text_muted))
                                    .child(section_title),
                            )
                            .children(entries.into_iter().map(|entry| {
                                let visible = !hidden_ids.contains(entry.id);
                                let id = entry.id;
                                div()
                                    .id(gpui::ElementId::Name(format!("customizer-{id}").into()))
                                    .px(px(8.))
                                    .py(px(5.))
                                    .rounded(px(7.))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .min_w_0()
                                            .child(
                                                entry
                                                    .icon
                                                    .render(14.)
                                                    .text_color(rgb(if visible {
                                                        p.text
                                                    } else {
                                                        p.text_muted
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(rgb(if visible {
                                                        p.text
                                                    } else {
                                                        p.text_muted
                                                    }))
                                                    .truncate()
                                                    .child(entry.title),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .size(px(15.))
                                            .rounded(px(4.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .flex_shrink_0()
                                            .border_1()
                                            .border_color(rgb(if visible {
                                                p.accent
                                            } else {
                                                p.border
                                            }))
                                            .when(visible, |box_el| {
                                                box_el
                                                    .bg(rgb(p.accent))
                                                    .text_color(rgb(0xffffff))
                                                    .child(Icon::Check.render(10.))
                                            }),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_nav_visibility(id, cx);
                                    }))
                            }))
                    },
                )),
        )
        .child(
            div()
                .px(px(12.))
                .py(px(8.))
                .border_t_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.panel))
                .text_size(px(10.5))
                .text_color(rgb(p.text_muted))
                .child(format!(
                    "隐藏后的模块仍可通过 {} 快速直达",
                    switcher_shortcut_hint()
                )),
        );

    deferred(
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(rgba(0x00000018))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.set_customizer_open(false, cx);
                }),
            )
            .child(panel),
    )
    .with_priority(95)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_command_covers_all_nav_entries_and_workbench_commands() {
        for entry in NAV_ENTRIES {
            assert_eq!(
                resolve_command(entry.id),
                Some(SwitcherCommand::Navigate(entry.route)),
                "missing switcher command for {}",
                entry.id
            );
        }
        assert_eq!(
            resolve_command(CMD_TOGGLE_SPLIT),
            Some(SwitcherCommand::ToggleSplit)
        );
        assert_eq!(
            resolve_command(CMD_SWAP_SPLIT),
            Some(SwitcherCommand::SwapSplitPanes)
        );
        assert_eq!(
            resolve_command(CMD_NAV_BACK),
            Some(SwitcherCommand::NavBack)
        );
        assert_eq!(
            resolve_command(CMD_NAV_FORWARD),
            Some(SwitcherCommand::NavForward)
        );
        assert_eq!(
            resolve_command(CMD_PROJECTS_WITH_AGENT),
            Some(SwitcherCommand::OpenProjectsWithAgent)
        );
        assert_eq!(
            resolve_command(CMD_POPOUT_CURRENT),
            Some(SwitcherCommand::PopoutCurrent)
        );
        assert_eq!(
            resolve_command(CMD_TOGGLE_GIT_LOG),
            Some(SwitcherCommand::ToggleGitLog)
        );
        assert_eq!(
            resolve_command(CMD_TOGGLE_TERMINAL),
            Some(SwitcherCommand::ToggleTerminal)
        );
        assert_eq!(
            resolve_command(CMD_TOGGLE_THEME),
            Some(SwitcherCommand::ToggleTheme)
        );
        assert_eq!(
            resolve_command(CMD_CUSTOMIZE_RAIL),
            Some(SwitcherCommand::ToggleRailCustomizer)
        );
        assert_eq!(
            resolve_command(CMD_RESET_RAIL),
            Some(SwitcherCommand::ResetRailVisibility)
        );
        assert_eq!(resolve_command("cmd:nonexistent"), None);
    }
}
