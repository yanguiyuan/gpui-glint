//! Workbench heterogeneous TabBar and dirty-item close confirmation modal
//! backed by `PlatformHostState::tabs` (`glint_workbench_core::pane::TabWorkspace`).

use crate::{Destination, Workbench};
use crate::items::{PendingClosePrompt, SplitDragState};
use glint_platform::item::{CloseAction, ItemHandle};
use glint_platform::snapshot::{DockSide, SplitAxis};
use glint_platform::workspace::ItemId;
use glint_workbench_core::pane::{CloseOutcome, ClosePlan, ConfirmClosePlan, OpenMode, PaneId};
use glint_workbench_core::split_tree::PaneNode;
use gpui::{
    AnyElement, Context, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, px, rgb,
    rgba,
};
use gpui_glint::components::{Icon, ResizableDivider};
use gpui_glint::theme::ThemePreset;

#[allow(dead_code)]
pub(crate) fn open_tab_item(
    this: &mut Workbench,
    item: Box<dyn ItemHandle>,
    mode: OpenMode,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) -> Option<(ItemId, bool)> {
    let pane_id = this.platform.tabs.active_pane_id();
    let result = this.platform.tabs.open_in_pane(pane_id, item, mode);
    if let Some((id, _)) = result {
        this.navigate_to(Destination::Item(id), true, window, cx);
    }
    result
}

pub(super) fn focus_workspace(this: &mut Workbench, window: &mut Window, cx: &mut Context<Workbench>) {
    if this.platform.tabs.active_item().is_none()
        && !this.platform.docks.any_visible()
        && let Some(id) = this.platform.docks.dock(DockSide::Left).active
    {
        this.platform.docks.show_tool(id);
    }
    if let Some(handle) = this
        .platform
        .tabs
        .active_item()
        .and_then(|item| item.focus_handle(cx))
    {
        window.focus(&handle, cx);
    } else {
        window.blur();
    }
}

pub(crate) fn request_close_tab(
    this: &mut Workbench,
    pane_id: PaneId,
    item_id: ItemId,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    match this.platform.tabs.begin_close(pane_id, item_id, cx) {
        ClosePlan::Immediate(outcome) => apply_close_outcome(this, outcome, window, cx),
        ClosePlan::Pending(task) => {
            let (epoch, task_id, _cancel) = this.platform.begin_workspace_task();
            let weak = cx.entity().downgrade();
            window
                .spawn(cx, async move |cx| {
                    let decision = task.await;
                    let _ = cx.update(|window, cx| {
                        weak.update(cx, |wb, cx| {
                            let mut applied_outcome = None;
                            wb.platform
                                .complete_workspace_task(&epoch, task_id, |platform| {
                                    applied_outcome = Some(
                                        platform
                                            .tabs
                                            .finish_prepare_close(pane_id, item_id, decision),
                                    );
                                });
                            if let Some(outcome) = applied_outcome {
                                apply_close_outcome(wb, outcome, window, cx);
                            }
                        })
                    });
                })
                .detach();
        }
    }
}

#[cfg(feature = "api")]
pub(crate) fn open_api_request_tab(
    this: &mut Workbench,
    target: crate::items::ApiRequestTarget<'_>,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    if let Some((_, item_id, _)) = this.platform.open_api_request(target, cx) {
        this.navigate_to(Destination::Item(item_id), true, window, cx);
    }
}

pub(crate) fn confirm_close_tab(
    this: &mut Workbench,
    action: CloseAction,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let Some(prompt) = this.platform.pending_close.clone() else {
        return;
    };
    if let Some(window_items) = prompt.window_close_items {
        match action {
            CloseAction::Cancel => {
                this.platform.pending_close = None;
                this.sync_web_occlusion(cx);
                cx.notify();
            }
            CloseAction::Discard => {
                this.platform.allow_window_close = true;
                this.platform.pending_close = None;
                this.sync_web_occlusion(cx);
                window.remove_window();
            }
            CloseAction::Save => {
                let targets: Vec<(PaneId, ItemId)> = window_items
                    .iter()
                    .map(|entry| (entry.pane_id, entry.item_id))
                    .collect();
                let save_tasks = this.platform.tabs.save_items(&targets, cx);
                let weak_wb = cx.entity().downgrade();
                window
                    .spawn(cx, async move |cx| {
                        let mut first_error: Option<String> = None;
                        for (_, _, task) in save_tasks {
                            if let Err(err) = task.await
                                && first_error.is_none()
                            {
                                first_error = Some(err.to_string());
                            }
                        }
                        let _ = cx.update(|window, cx| {
                            let _ = weak_wb.update(cx, |wb, cx| {
                                if let Some(err) = first_error {
                                    if let Some(existing) = &mut wb.platform.pending_close {
                                        existing.error = Some(err);
                                    }
                                    cx.notify();
                                } else {
                                    wb.platform.allow_window_close = true;
                                    wb.platform.pending_close = None;
                                    wb.sync_web_occlusion(cx);
                                    window.remove_window();
                                }
                            });
                        });
                    })
                    .detach();
            }
        }
        return;
    }

    let pane_id = prompt.pane_id;
    let item_id = prompt.item_id;
    match this
        .platform
        .tabs
        .begin_confirm_close(pane_id, item_id, action, cx)
    {
        ConfirmClosePlan::Immediate(outcome) => apply_close_outcome(this, outcome, window, cx),
        ConfirmClosePlan::Saving(task) => {
            let (epoch, task_id, _cancel) = this.platform.begin_workspace_task();
            let weak = cx.entity().downgrade();
            window
                .spawn(cx, async move |cx| {
                    let result = task.await;
                    let _ = cx.update(|window, cx| {
                        weak.update(cx, |wb, cx| {
                            let mut applied_outcome = None;
                            wb.platform
                                .complete_workspace_task(&epoch, task_id, |platform| {
                                    applied_outcome = Some(
                                        platform.tabs.finish_save_close(pane_id, item_id, result),
                                    );
                                });
                            if let Some(outcome) = applied_outcome {
                                apply_close_outcome(wb, outcome, window, cx);
                            }
                        })
                    });
                })
                .detach();
        }
    }
}

fn apply_close_outcome(
    this: &mut Workbench,
    outcome: CloseOutcome,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    let closed = if let CloseOutcome::Closed(id) = &outcome {
        this.platform.history.forget(Destination::Item(*id));
        true
    } else { false };
    this.platform.apply_close_outcome(outcome, cx);
    if closed && this.platform.history.in_workspace() {
        let tabs = &mut this.platform.tabs;
        if tabs.active_item().is_none() {
            let remaining = tabs
                .panes()
                .iter()
                .find(|pane| !pane.is_empty())
                .map(|pane| pane.id());
            if let Some(id) = remaining {
                tabs.set_active_pane(id);
            } else {
                this.navigate_to(Destination::Route(this.panes.primary), false, window, cx);
                return;
            }
        }
        this.navigate_to(Destination::workspace(&this.platform.tabs), false, window, cx);
    }
    this.sync_web_occlusion(cx);
    cx.notify();
}

/// The user can enter an empty workspace through the rail to open the first item.
pub(super) fn render_workspace(
    this: &Workbench,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> AnyElement {

    let center = render_split_node(this, this.platform.split_tree.root(), Vec::new(), theme, cx);
    let left_dock = render_dock_panel(this, DockSide::Left, theme, cx);
    let right_dock = render_dock_panel(this, DockSide::Right, theme, cx);
    let bottom_dock = render_dock_panel(this, DockSide::Bottom, theme, cx);

    let middle_row = div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_row()
        .children(left_dock)
        .child(div().flex_1().min_w_0().min_h_0().child(center))
        .children(right_dock);

    let panes = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .min_h_0()
        .child(middle_row)
        .children(bottom_dock);

    let mut controls = div().flex().items_center().gap_2()
        .child(this.route_indicator.clone())
        .child("工作区标签页");
    for (side, label) in [
        (DockSide::Left, "左侧工具"),
        (DockSide::Right, "右侧工具"),
        (DockSide::Bottom, "底部工具"),
    ] {
        let dock = this.platform.docks.dock(side);
        if let Some(id) = dock.active {
            controls = controls.child(
                div()
                    .id(("toggle-workspace-dock", side as usize))
                    .cursor_pointer()
                    .text_color(rgb(if dock.visible {
                        theme.palette().accent
                    } else {
                        theme.palette().text_muted
                    }))
                    .on_click(cx.listener(move |wb, _, _, cx| {
                        wb.platform.docks.toggle_tool(id);
                        cx.notify();
                    }))
                    .child(label),
            );
        }
    }
    this.render_workspace_shell(panes.into_any_element(), controls.into_any_element(), theme)
}

fn split_path_id(path: &[bool]) -> String {
    let mut id = String::from("split-tree-divider");
    for &branch in path {
        id.push(if branch { '1' } else { '0' });
    }
    id
}

fn render_split_node(
    this: &Workbench,
    node: &PaneNode,
    path: Vec<bool>,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let p = theme.palette();
    match node {
        PaneNode::Leaf(pane_id) => {
            let Some(pane) = this.platform.tabs.pane(*pane_id) else {
                return div().size_full().into_any_element();
            };
            let tab_bar = render_tab_bar(*pane_id, pane, theme, cx);
            let body = pane
                .active_item()
                .map(|item| item.view().into_any_element())
                .unwrap_or_else(|| {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .child("从工具窗口打开标签页，或在侧栏选择模块")
                        .into_any_element()
                });
            div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .min_w_0()
                .child(tab_bar)
                .child(div().flex_1().min_h_0().min_w_0().size_full().child(body))
                .into_any_element()
        }
        PaneNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let mut first_path = path.clone();
            first_path.push(false);
            let mut second_path = path.clone();
            second_path.push(true);

            let first_el = render_split_node(this, first, first_path, theme, cx);
            let second_el = render_split_node(this, second, second_path, theme, cx);
            let first_weight = (*ratio).clamp(0.15, 0.85);
            let second_weight = (1.0 - first_weight).max(0.15);

            let is_dragging = this
                .platform
                .split_drag
                .as_ref()
                .is_some_and(|drag| drag.path == path);
            let divider_id = split_path_id(&path);
            let bounds_map = this.platform.split_bounds.clone();
            let bounds_path = path.clone();
            let drag_path = path.clone();
            let drag_axis = *axis;
            let current_ratio = first_weight;

            let bounds_probe = gpui::canvas(
                move |bounds, _, _| {
                    let w = f32::from(bounds.size.width);
                    let h = f32::from(bounds.size.height);
                    if w > 100.0 && h > 100.0 {
                        bounds_map.borrow_mut().insert(bounds_path.clone(), (w, h));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0();

            let on_divider_down = cx.listener(move |wb, event: &gpui::MouseDownEvent, _, cx| {
                let (w, h) = wb
                    .platform
                    .split_bounds
                    .borrow()
                    .get(&drag_path)
                    .copied()
                    .unwrap_or((1000.0, 700.0));
                let (start_pos, container_px) = match drag_axis {
                    SplitAxis::Horizontal => (f32::from(event.position.x), w),
                    SplitAxis::Vertical => (f32::from(event.position.y), h),
                };
                wb.platform.split_drag = Some(SplitDragState {
                    path: drag_path.clone(),
                    axis: drag_axis,
                    start_pos,
                    start_ratio: current_ratio,
                    container_px,
                });
                cx.stop_propagation();
            });

            match axis {
                SplitAxis::Horizontal => div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .min_w_0()
                    .min_h_0()
                    .child(bounds_probe)
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(first_weight))
                            .min_w_0()
                            .h_full()
                            .child(first_el),
                    )
                    .child(
                        div()
                            .w(px(6.))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                ResizableDivider::horizontal(divider_id)
                                    .overlay(true)
                                    .thickness(6.)
                                    .theme(theme)
                                    .dragging(is_dragging)
                                    .render()
                                    .on_mouse_down(MouseButton::Left, on_divider_down),
                            ),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(second_weight))
                            .min_w_0()
                            .h_full()
                            .child(second_el),
                    )
                    .into_any_element(),
                SplitAxis::Vertical => div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .min_h_0()
                    .child(bounds_probe)
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(first_weight))
                            .min_h_0()
                            .w_full()
                            .child(first_el),
                    )
                    .child(
                        div()
                            .h(px(6.))
                            .w_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                ResizableDivider::vertical(divider_id)
                                    .overlay(true)
                                    .thickness(6.)
                                    .theme(theme)
                                    .dragging(is_dragging)
                                    .render()
                                    .on_mouse_down(MouseButton::Left, on_divider_down),
                            ),
                    )
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(second_weight))
                            .min_h_0()
                            .w_full()
                            .child(second_el),
                    )
                    .into_any_element(),
            }
        }
    }
}

fn render_dock_panel(
    this: &Workbench,
    side: DockSide,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let dock = this.platform.docks.dock(side);
    let handle = this.platform.docks.active_handle(side)?;
    let active_id = dock.active;
    let view = handle.view();
    let p = theme.palette();

    let tool_tabs: Vec<AnyElement> = dock
        .tool_ids
        .iter()
        .filter_map(|&tool_id| {
            let tool = this.platform.docks.handle(tool_id)?;
            let is_active = active_id == Some(tool_id);
            let title = tool.title(cx);
            Some(
                div()
                    .id(tool_id)
                    .px(px(6.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(px(11.5))
                    .when(is_active, |el| {
                        el.bg(rgb(p.surface))
                            .text_color(rgb(p.text))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .when(!is_active, |el| {
                        el.text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    })
                    .on_click(cx.listener(move |wb, _, _, cx| {
                        wb.platform.docks.show_tool(tool_id);
                        cx.notify();
                    }))
                    .child(title)
                    .into_any_element(),
            )
        })
        .collect();

    let header = div()
        .w_full()
        .h(px(30.))
        .px(px(8.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .bg(rgb(p.panel))
        .border_b_1()
        .border_color(rgb(p.border))
        .child(div().flex().items_center().gap(px(4.)).children(tool_tabs))
        .child(
            div()
                .id(("dock-hide", side as usize))
                .size(px(18.))
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                .on_click(cx.listener(move |wb, _, _, cx| {
                    wb.platform.docks.hide_dock(side);
                    cx.notify();
                }))
                .child(Icon::Close.render(10.)),
        );

    let panel = match side {
        DockSide::Left => div()
            .w(px(dock.size))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(p.border)),
        DockSide::Right => div()
            .w(px(dock.size))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(p.border)),
        DockSide::Bottom => div()
            .h(px(dock.size))
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(p.border)),
    };

    Some(
        panel
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .bg(rgb(p.surface))
            .child(header)
            .child(div().flex_1().min_h_0().min_w_0().child(view))
            .into_any_element(),
    )
}

fn render_tab_bar(
    pane_id: PaneId,
    pane: &glint_workbench_core::pane::Pane,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let p = theme.palette();
    let active_id = pane.active_id();

    let tabs: Vec<AnyElement> = pane
        .items()
        .iter()
        .map(|item| {
            let item_id = item.id();
            let is_active = active_id == Some(item_id);
            let is_dirty = item.is_dirty(cx);
            let is_pinned = pane.is_pinned(item_id);
            let title = item.title(cx);

            div()
                .id(("workbench-tab", item_id.0))
                .h(px(30.))
                .px(px(10.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .when(is_active, |el| {
                    el.bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_color(rgb(p.text))
                })
                .when(!is_active, |el| {
                    el.text_color(rgb(p.text_muted))
                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                })
                .when(is_pinned, |el| {
                    el.child(
                        div()
                            .size(px(5.))
                            .rounded(px(3.))
                            .bg(rgb(p.accent))
                            .flex_shrink_0(),
                    )
                })
                .child(div().max_w(px(180.)).truncate().child(title))
                .when(is_dirty, |el| {
                    el.child(
                        div()
                            .size(px(6.))
                            .rounded(px(3.))
                            .bg(rgb(p.accent))
                            .flex_shrink_0(),
                    )
                })
                .child(
                    div()
                        .id(("workbench-tab-close", item_id.0))
                        .size(px(18.))
                        .rounded(px(4.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(rgb(p.text_muted))
                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            request_close_tab(this, pane_id, item_id, window, cx);
                        }))
                        .child(Icon::Close.render(11.)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.navigate_to(Destination::Item(item_id), true, window, cx);
                }))
                .into_any_element()
        })
        .collect();

    div()
        .w_full()
        .h(px(38.))
        .px(px(10.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap(px(4.))
        .bg(rgb(p.panel))
        .border_b_1()
        .border_color(rgb(p.border))
        .children(tabs)
        .into_any_element()
}

pub(super) fn render_close_confirm_modal(
    prompt: &PendingClosePrompt,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> AnyElement {
    let p = theme.palette();
    let title = prompt.title.clone();
    let resource_hint = prompt.resource.as_ref().map(|r| r.as_str().to_owned());
    let error_text = prompt.error.clone();
    let window_items = prompt.window_close_items.clone();
    let is_window_close = window_items.is_some();
    let heading = if is_window_close {
        "关闭窗口前保存更改？"
    } else {
        "保存更改？"
    };
    let save_label = if is_window_close {
        "全部保存并关闭"
    } else {
        "保存并关闭"
    };

    let body_details = if let Some(items) = window_items {
        let count = items.len();
        let rows = items.into_iter().map(|entry| {
            let line = match entry.resource {
                Some(uri) => format!("• {} ({})", entry.title, uri.as_str()),
                None => format!("• {}", entry.title),
            };
            div()
                .text_size(px(11.5))
                .text_color(rgb(p.text_muted))
                .truncate()
                .child(line)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!(
                        "有 {count} 个未保存的项目，关闭窗口前是否全部保存？"
                    )),
            )
            .children(rows)
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(rgb(p.text_muted))
                    .child(format!("“{title}” 有未保存的更改，关闭前是否保存？")),
            )
            .when_some(resource_hint, |el, uri| {
                el.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(p.text_muted))
                        .truncate()
                        .child(uri),
                )
            })
    };

    let panel = div()
        .w(px(400.))
        .p(px(16.))
        .rounded(px(12.))
        .bg(rgb(p.surface))
        .border_1()
        .border_color(rgb(p.border))
        .flex()
        .flex_col()
        .gap(px(12.))
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            cx.stop_propagation();
        })
        .child(
            div()
                .text_size(px(14.))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(p.text))
                .child(heading),
        )
        .child(body_details)
        .when_some(error_text, |el, err| {
            el.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(6.))
                    .bg(rgba(0xef444418))
                    .border_1()
                    .border_color(rgb(0xef4444))
                    .text_size(px(11.5))
                    .text_color(rgb(0xef4444))
                    .child(err),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(8.))
                .child(
                    div()
                        .id("close-confirm-cancel")
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(12.))
                        .text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            confirm_close_tab(this, CloseAction::Cancel, window, cx);
                        }))
                        .child("取消"),
                )
                .child(
                    div()
                        .id("close-confirm-discard")
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(12.))
                        .text_color(rgb(p.text))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)))
                        .on_click(cx.listener(|this, _, window, cx| {
                            confirm_close_tab(this, CloseAction::Discard, window, cx);
                        }))
                        .child("不保存"),
                )
                .child(
                    div()
                        .id("close-confirm-save")
                        .px(px(12.))
                        .py(px(6.))
                        .rounded(px(6.))
                        .bg(rgb(p.accent))
                        .text_size(px(12.))
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| {
                            confirm_close_tab(this, CloseAction::Save, window, cx);
                        }))
                        .child(save_label),
                ),
        );

    deferred(
        div()
            .absolute()
            .inset_0()
            .size_full()
            .bg(rgba(0x00000040))
            .flex()
            .items_center()
            .justify_center()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    confirm_close_tab(this, CloseAction::Cancel, window, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    confirm_close_tab(this, CloseAction::Cancel, window, cx);
                }
            }))
            .child(panel),
    )
    .with_priority(98)
    .into_any_element()
}
