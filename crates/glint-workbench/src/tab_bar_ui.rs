//! Workbench heterogeneous TabBar and dirty-item close confirmation modal
//! backed by `PlatformHostState::tabs` (`glint_workbench_core::pane::TabWorkspace`).

use crate::Workbench;
use crate::items::PendingClosePrompt;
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
use gpui_glint::components::Icon;
use gpui_glint::theme::ThemePreset;

#[allow(dead_code)]
pub(crate) fn open_tab_item(
    this: &mut Workbench,
    item: Box<dyn ItemHandle>,
    mode: OpenMode,
    cx: &mut Context<Workbench>,
) -> Option<(ItemId, bool)> {
    let pane_id = this.platform.tabs.active_pane_id();
    let result = this.platform.tabs.open_in_pane(pane_id, item, mode);
    cx.notify();
    result
}

pub(crate) fn activate_tab(
    this: &mut Workbench,
    pane_id: PaneId,
    item_id: ItemId,
    window: &mut Window,
    cx: &mut Context<Workbench>,
) {
    this.platform.tabs.set_active_pane(pane_id);
    if let Some(pane) = this.platform.tabs.pane_mut(pane_id) {
        pane.activate(item_id);
    }
    if let Some(handle) = this
        .platform
        .tabs
        .pane(pane_id)
        .and_then(|pane| pane.item(item_id))
        .and_then(|item| item.focus_handle(cx))
    {
        window.focus(&handle, cx);
    }
    cx.notify();
}

pub(crate) fn request_close_tab(
    this: &mut Workbench,
    pane_id: PaneId,
    item_id: ItemId,
    cx: &mut Context<Workbench>,
) {
    match this.platform.tabs.begin_close(pane_id, item_id, cx) {
        ClosePlan::Immediate(outcome) => apply_close_outcome(this, outcome, cx),
        ClosePlan::Pending(task) => {
            cx.spawn(async move |weak, cx| {
                let decision = task.await;
                let _ = weak.update(cx, |wb, cx| {
                    let outcome = wb
                        .platform
                        .tabs
                        .finish_prepare_close(pane_id, item_id, decision);
                    apply_close_outcome(wb, outcome, cx);
                });
            })
            .detach();
        }
    }
}

pub(crate) fn confirm_close_tab(
    this: &mut Workbench,
    action: CloseAction,
    cx: &mut Context<Workbench>,
) {
    let Some(prompt) = this.platform.pending_close.clone() else {
        return;
    };
    let pane_id = prompt.pane_id;
    let item_id = prompt.item_id;
    match this
        .platform
        .tabs
        .begin_confirm_close(pane_id, item_id, action, cx)
    {
        ConfirmClosePlan::Immediate(outcome) => apply_close_outcome(this, outcome, cx),
        ConfirmClosePlan::Saving(task) => {
            cx.spawn(async move |weak, cx| {
                let result = task.await;
                let _ = weak.update(cx, |wb, cx| {
                    let outcome = wb.platform.tabs.finish_save_close(pane_id, item_id, result);
                    apply_close_outcome(wb, outcome, cx);
                });
            })
            .detach();
        }
    }
}

fn apply_close_outcome(this: &mut Workbench, outcome: CloseOutcome, cx: &mut Context<Workbench>) {
    this.platform.apply_close_outcome(outcome, cx);
    this.sync_web_occlusion(cx);
    cx.notify();
}

/// Render the recursive `SplitTree` + visible Left/Right/Bottom `DockLayout` when at least one
/// heterogeneous item is open; returns `None` so legacy route rendering remains untouched.
pub(super) fn render_active_tab_workspace(
    this: &Workbench,
    theme: ThemePreset,
    cx: &mut Context<Workbench>,
) -> Option<AnyElement> {
    let has_open_items = this
        .platform
        .tabs
        .panes()
        .iter()
        .any(|pane| !pane.is_empty());
    if !has_open_items {
        return None;
    }

    let center = render_split_node(this, this.platform.split_tree.root(), theme, cx);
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

    Some(
        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(middle_row)
            .children(bottom_dock)
            .into_any_element(),
    )
}

fn render_split_node(
    this: &Workbench,
    node: &PaneNode,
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
                        .child("空白分屏")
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
            let first_el = render_split_node(this, first, theme, cx);
            let second_el = render_split_node(this, second, theme, cx);
            let first_weight = (*ratio).clamp(0.15, 0.85);
            let second_weight = (1.0 - first_weight).max(0.15);
            match axis {
                SplitAxis::Horizontal => div()
                    .size_full()
                    .flex()
                    .flex_row()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(first_weight))
                            .min_w_0()
                            .h_full()
                            .child(first_el),
                    )
                    .child(div().w(px(1.)).h_full().flex_shrink_0().bg(rgb(p.border)))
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
                    .size_full()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .min_h_0()
                    .child(
                        div()
                            .flex_grow(1.)
                            .flex_basis(gpui::relative(first_weight))
                            .min_h_0()
                            .w_full()
                            .child(first_el),
                    )
                    .child(div().h(px(1.)).w_full().flex_shrink_0().bg(rgb(p.border)))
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
    let title = handle.title(cx);
    let view = handle.view();
    let p = theme.palette();

    let header = div()
        .w_full()
        .h(px(30.))
        .px(px(10.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .bg(rgb(p.panel))
        .border_b_1()
        .border_color(rgb(p.border))
        .text_size(px(11.5))
        .text_color(rgb(p.text_muted))
        .child(title)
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
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            request_close_tab(this, pane_id, item_id, cx);
                        }))
                        .child(Icon::Close.render(11.)),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    activate_tab(this, pane_id, item_id, window, cx);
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

    let panel = div()
        .w(px(380.))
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
                .child("保存更改？"),
        )
        .child(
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
                }),
        )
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            confirm_close_tab(this, CloseAction::Cancel, cx);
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            confirm_close_tab(this, CloseAction::Discard, cx);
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
                        .on_click(cx.listener(|this, _, _, cx| {
                            confirm_close_tab(this, CloseAction::Save, cx);
                        }))
                        .child("保存并关闭"),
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
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    confirm_close_tab(this, CloseAction::Cancel, cx);
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    confirm_close_tab(this, CloseAction::Cancel, cx);
                }
            }))
            .child(panel),
    )
    .with_priority(98)
    .into_any_element()
}
