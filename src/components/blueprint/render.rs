use super::*;
use gpui::{
    AnyElement, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Render, ScrollWheelEvent,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::*, px, rgb, rgba,
};

fn alpha(hex: u32, a: u8) -> gpui::Rgba {
    rgba((hex << 8) | u32::from(a))
}

impl Render for BlueprintGraph {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let vp = self.viewport_bounds.get();
        let vw = f32::from(vp.size.width);
        let vh = f32::from(vp.size.height);
        self.maybe_apply_deferred_fit(vw, vh);

        let theme = crate::theme::resolve_theme(self.theme, cx);
        let dark = theme.is_dark();
        let p = theme.palette();
        let zoom = self.zoom;
        let pan = self.pan;
        let read_only = self.read_only;

        let active_wire_anchor = match &self.drag_mode {
            Some(DragMode::ConnectWire {
                anchor_node,
                anchor_pin,
                anchor_dir,
                kind,
                snap_target,
                ..
            }) => Some((
                anchor_node.clone(),
                anchor_pin.clone(),
                *anchor_dir,
                *kind,
                snap_target
                    .as_ref()
                    .map(|(n, p, d, _)| (n.clone(), p.clone(), *d)),
            )),
            _ => None,
        };

        let mut node_elements: Vec<AnyElement> = Vec::with_capacity(self.data.nodes.len());
        for (n_idx, node) in self.data.nodes.iter().enumerate() {
            let (sx, sy) = world_to_screen(node.position, pan, zoom);
            let width_px = node.width * zoom;
            let selected = self.selected_node.as_deref() == Some(node.id.as_str());
            let tone_color = node.tone.header_color();
            let node_id_for_drag = node.id.clone();
            let node_id_for_remove = node.id.clone();
            let exec_badge = node.execution.badge();
            let border_color = if selected {
                rgb(p.accent)
            } else if let Some(glow) = node.execution.glow_color() {
                rgb(glow)
            } else {
                alpha(if dark { 0xffffff } else { 0x0f172a }, if dark { 0x26 } else { 0x22 })
            };
            let body_bg = if dark {
                alpha(0x1f242e, 0xf2)
            } else {
                alpha(0xffffff, 0xf6)
            };
            let header_bg = if dark {
                alpha(tone_color, 0xcc)
            } else {
                alpha(tone_color, 0xe8)
            };
            let font_scale = zoom.clamp(0.72, 1.15);

            let pin_rows = node.inputs.len().max(node.outputs.len());
            let mut body_rows = div()
                .w_full()
                .py(px(NODE_PIN_PAD_Y * zoom))
                .flex()
                .flex_col();

            for row_idx in 0..pin_rows {
                let in_pin = node.inputs.get(row_idx);
                let out_pin = node.outputs.get(row_idx);

                let left_cell = if let Some(pin) = in_pin {
                    let connected =
                        pin_is_connected(&self.data, &node.id, &pin.id, PinDirection::Input);
                    let snapped = active_wire_anchor.as_ref().is_some_and(|(_, _, _, _, snap)| {
                        snap.as_ref().is_some_and(|(sn, sp, sd)| {
                            *sd == PinDirection::Input && sn == &node.id && sp == &pin.id
                        })
                    });
                    let anchor_node = node.id.clone();
                    let anchor_pin = pin.id.clone();
                    let pin_kind = pin.kind;
                    let glyph = canvas::render_pin_glyph(
                        pin.kind,
                        connected,
                        snapped,
                        dark,
                        13.0 * zoom.clamp(0.75, 1.25),
                    );
                    let mut el = div()
                        .id(SharedString::from(format!("bp-pin-in-{n_idx}-{row_idx}")))
                        .h(px(NODE_PIN_ROW_HEIGHT * zoom))
                        .pl(px(9.0 * zoom))
                        .pr(px(4.0 * zoom))
                        .flex()
                        .items_center()
                        .gap(px(5.0 * zoom))
                        .when(!read_only, |d| d.cursor_pointer())
                        .child(glyph);
                    if !pin.label.is_empty() {
                        el = el.child(
                            div()
                                .text_size(px(11.0 * font_scale))
                                .text_color(rgb(if dark { 0xe2e8f0 } else { p.text }))
                                .truncate()
                                .child(pin.label.clone()),
                        );
                    }
                    if !read_only {
                        el = el.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window.focus(&this.focus, cx);
                                if event.modifiers.alt {
                                    this.disconnect_pin(
                                        &anchor_node,
                                        &anchor_pin,
                                        PinDirection::Input,
                                        cx,
                                    );
                                    return;
                                }
                                let Some(node_ref) =
                                    this.data.nodes.iter().find(|n| n.id == anchor_node)
                                else {
                                    return;
                                };
                                let Some(anchor_world) = pin_world_position(
                                    node_ref,
                                    &anchor_pin,
                                    PinDirection::Input,
                                ) else {
                                    return;
                                };
                                let local = this.window_to_local(event.position);
                                this.drag_mode = Some(DragMode::ConnectWire {
                                    anchor_node: anchor_node.clone(),
                                    anchor_pin: anchor_pin.clone(),
                                    anchor_dir: PinDirection::Input,
                                    kind: pin_kind,
                                    anchor_world,
                                    cursor_local: local,
                                    snap_target: None,
                                });
                                cx.notify();
                            }),
                        );
                    }
                    el.into_any_element()
                } else {
                    div().h(px(NODE_PIN_ROW_HEIGHT * zoom)).into_any_element()
                };

                let right_cell = if let Some(pin) = out_pin {
                    let connected =
                        pin_is_connected(&self.data, &node.id, &pin.id, PinDirection::Output);
                    let snapped = active_wire_anchor.as_ref().is_some_and(|(_, _, _, _, snap)| {
                        snap.as_ref().is_some_and(|(sn, sp, sd)| {
                            *sd == PinDirection::Output && sn == &node.id && sp == &pin.id
                        })
                    });
                    let anchor_node = node.id.clone();
                    let anchor_pin = pin.id.clone();
                    let pin_kind = pin.kind;
                    let glyph = canvas::render_pin_glyph(
                        pin.kind,
                        connected,
                        snapped,
                        dark,
                        13.0 * zoom.clamp(0.75, 1.25),
                    );
                    let mut el = div()
                        .id(SharedString::from(format!("bp-pin-out-{n_idx}-{row_idx}")))
                        .h(px(NODE_PIN_ROW_HEIGHT * zoom))
                        .pl(px(4.0 * zoom))
                        .pr(px(9.0 * zoom))
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(5.0 * zoom))
                        .when(!read_only, |d| d.cursor_pointer());
                    if !pin.label.is_empty() {
                        el = el.child(
                            div()
                                .text_size(px(11.0 * font_scale))
                                .text_color(rgb(if dark { 0xe2e8f0 } else { p.text }))
                                .truncate()
                                .child(pin.label.clone()),
                        );
                    }
                    el = el.child(glyph);
                    if !read_only {
                        el = el.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                window.focus(&this.focus, cx);
                                if event.modifiers.alt {
                                    this.disconnect_pin(
                                        &anchor_node,
                                        &anchor_pin,
                                        PinDirection::Output,
                                        cx,
                                    );
                                    return;
                                }
                                let Some(node_ref) =
                                    this.data.nodes.iter().find(|n| n.id == anchor_node)
                                else {
                                    return;
                                };
                                let Some(anchor_world) = pin_world_position(
                                    node_ref,
                                    &anchor_pin,
                                    PinDirection::Output,
                                ) else {
                                    return;
                                };
                                let local = this.window_to_local(event.position);
                                this.drag_mode = Some(DragMode::ConnectWire {
                                    anchor_node: anchor_node.clone(),
                                    anchor_pin: anchor_pin.clone(),
                                    anchor_dir: PinDirection::Output,
                                    kind: pin_kind,
                                    anchor_world,
                                    cursor_local: local,
                                    snap_target: None,
                                });
                                cx.notify();
                            }),
                        );
                    }
                    el.into_any_element()
                } else {
                    div().h(px(NODE_PIN_ROW_HEIGHT * zoom)).into_any_element()
                };

                body_rows = body_rows.child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(left_cell)
                        .child(right_cell),
                );
            }

            let border_width = if selected { 2.0 } else { 1.0 };
            let card_radius = 9.0 * zoom.clamp(0.75, 1.15);
            let inner_radius = (card_radius - border_width).max(0.0);
            let card = div()
                .id(SharedString::from(format!("bp-node-{}", node.id)))
                .debug_selector({
                    let selector = format!("bp-node-{}", node.id);
                    move || selector.clone()
                })
                .absolute()
                .left(px(sx))
                .top(px(sy))
                .w(px(width_px))
                .rounded(px(card_radius))
                .border(px(border_width))
                .border_color(border_color)
                .bg(body_bg)
                .shadow_md()
                .overflow_hidden()
                .cursor(if read_only {
                    CursorStyle::PointingHand
                } else {
                    CursorStyle::OpenHand
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.focus, cx);
                        this.context_menu = None;
                        this.selected_edge = None;
                        if this.selected_node.as_deref() != Some(node_id_for_drag.as_str()) {
                            this.selected_node = Some(node_id_for_drag.clone());
                            cx.emit(BlueprintEvent::SelectNode(Some(node_id_for_drag.clone())));
                        }
                        if !this.read_only
                            && let Some(node_ref) =
                                this.data.nodes.iter().find(|n| n.id == node_id_for_drag)
                        {
                            let local = this.window_to_local(event.position);
                            let world = screen_to_world(local, this.pan, this.zoom);
                            this.drag_mode = Some(DragMode::MoveNode {
                                node_id: node_id_for_drag.clone(),
                                start_cursor_world: world,
                                start_node_pos: node_ref.position,
                                moved: false,
                            });
                        }
                        cx.notify();
                    }),
                )
                .child(
                    // UE-style tinted node header bar.
                    div()
                        .w_full()
                        .h(px(NODE_HEADER_HEIGHT * zoom))
                        .px(px(10.0 * zoom))
                        .rounded_t(px(inner_radius))
                        .bg(header_bg)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0 * zoom))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0 * zoom))
                                .when_some(node.icon, |row, icon| {
                                    row.child(
                                        icon.render(13.0 * font_scale)
                                            .text_color(rgb(0xffffff)),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.0 * font_scale))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(0xffffff))
                                        .truncate()
                                        .child(node.title.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(4.0 * zoom))
                                .when_some(exec_badge, |row, (label, badge_color)| {
                                    row.child(
                                        div()
                                            .px(px(5.0 * font_scale))
                                            .py(px(1.0 * font_scale))
                                            .rounded(px(999.0))
                                            .bg(alpha(0x0f172a, 0x88))
                                            .text_size(px(9.5 * font_scale))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(badge_color))
                                            .child(label),
                                    )
                                })
                                .when(exec_badge.is_none() && !node.subtitle.is_empty(), |row| {
                                    row.child(
                                        div()
                                            .text_size(px(9.5 * font_scale))
                                            .text_color(alpha(0xffffff, 0xc8))
                                            .child(node.subtitle.clone()),
                                    )
                                })
                                .when(!read_only && node.removable, |row| {
                                    row.child(
                                        div()
                                            .id(SharedString::from(format!("bp-del-{n_idx}")))
                                            .w(px(16.0 * font_scale))
                                            .h(px(16.0 * font_scale))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_color(alpha(0xffffff, 0xc8))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(alpha(0x000000, 0x38)).text_color(rgb(0xffffff)))
                                            .child(super::Icon::Close.render(10.0 * font_scale))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.remove_node_by_id(&node_id_for_remove, cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .child(body_rows)
                .when(!node.summary.trim().is_empty(), |card| {
                    card.child(
                        div()
                            .w_full()
                            .h(px(NODE_SUMMARY_HEIGHT * zoom))
                            .px(px(10.0 * zoom))
                            .rounded_b(px(inner_radius))
                            .flex()
                            .items_center()
                            .border_t_1()
                            .border_color(alpha(if dark { 0xffffff } else { 0x0f172a }, 0x16))
                            .bg(alpha(0x000000, if dark { 0x24 } else { 0x06 }))
                            .text_size(px(10.5 * font_scale))
                            .text_color(rgb(if dark { 0x94a3b8 } else { p.text_muted }))
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .child(node.summary.replace('\n', " ")),
                            ),
                    )
                });

            node_elements.push(card.into_any_element());
        }

        // Top-right HUD toolbar.
        let hud_bg = alpha(if dark { 0x0f1218 } else { p.surface }, 0xd8);
        let hud_btn = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(8.0))
                .h(px(24.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(px(11.0))
                .text_color(rgb(p.text))
                .hover(|s| s.bg(rgb(p.surface_subtle)))
                .child(label)
        };
        let has_selected_edge = !read_only && self.selected_edge.is_some();
        let selected_edge_id = self.selected_edge.clone();
        let hud = div()
            .id("bp-hud")
            .absolute()
            .top(px(10.0))
            .right(px(10.0))
            .p(px(4.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(rgb(p.border))
            .bg(hud_bg)
            .shadow_sm()
            .flex()
            .items_center()
            .gap(px(2.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .when(!read_only && !self.templates.is_empty(), |bar| {
                bar.child(
                    hud_btn("bp-add-node-btn", "＋ 添加节点").on_click(cx.listener(
                        |this, _, _, cx| {
                            if this.context_menu.is_some() {
                                this.context_menu = None;
                            } else {
                                let bounds = this.viewport_bounds.get();
                                let local = (
                                    (f32::from(bounds.size.width) * 0.42).max(120.0),
                                    (f32::from(bounds.size.height) * 0.25).max(72.0),
                                );
                                let world = snap_to_grid(screen_to_world(local, this.pan, this.zoom));
                                this.context_menu = Some(ContextMenuState {
                                    local_pos: local,
                                    world_pos: world,
                                });
                            }
                            cx.notify();
                        },
                    )),
                )
            })
            .when(has_selected_edge, |bar| {
                bar.child(
                    hud_btn("bp-disconnect-edge", "断开连线")
                        .text_color(rgb(theme.tokens().danger))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(edge_id) = &selected_edge_id {
                                this.remove_edge_by_id(edge_id, cx);
                            }
                        })),
                )
            })
            .when(!read_only, |bar| {
                bar.child(
                    hud_btn("bp-auto-layout", "自动排版")
                        .on_click(cx.listener(|this, _, _, cx| this.auto_layout(cx))),
                )
            })
            .child(
                hud_btn("bp-fit-view", "适应视图")
                    .on_click(cx.listener(|this, _, _, cx| this.fit_to_view(cx))),
            )
            .child(
                hud_btn("bp-zoom-out", "−").on_click(cx.listener(|this, _, _, cx| {
                    let b = this.viewport_bounds.get();
                    let center = (
                        f32::from(b.size.width) * 0.5,
                        f32::from(b.size.height) * 0.5,
                    );
                    this.set_zoom_at(this.zoom - 0.12, center);
                    cx.notify();
                })),
            )
            .child(
                div()
                    .px(px(4.0))
                    .text_size(px(11.0))
                    .text_color(rgb(p.text_muted))
                    .child(format!("{}%", (self.zoom * 100.0).round() as i32)),
            )
            .child(
                hud_btn("bp-zoom-in", "＋").on_click(cx.listener(|this, _, _, cx| {
                    let b = this.viewport_bounds.get();
                    let center = (
                        f32::from(b.size.width) * 0.5,
                        f32::from(b.size.height) * 0.5,
                    );
                    this.set_zoom_at(this.zoom + 0.12, center);
                    cx.notify();
                })),
            );

        // Context / Add-Node menu.
        let context_menu_el = self.context_menu.as_ref().and_then(|menu| {
            if self.read_only || self.templates.is_empty() {
                return None;
            }
            let bounds = self.viewport_bounds.get();
            let menu_w = 228.0;
            let menu_h = (self.templates.len() as f32 * 44.0 + 48.0).min(320.0);
            let max_x = (f32::from(bounds.size.width) - menu_w - 12.0).max(8.0);
            let max_y = (f32::from(bounds.size.height) - menu_h - 12.0).max(8.0);
            let mx = menu.local_pos.0.clamp(8.0, max_x);
            let my = menu.local_pos.1.clamp(8.0, max_y);
            let spawn_world = menu.world_pos;

            let items = self.templates.iter().enumerate().map(|(idx, tpl)| {
                let kind = tpl.kind.clone();
                let tone = tpl.tone.header_color();
                div()
                    .id(SharedString::from(format!("bp-tpl-{idx}")))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(p.surface_subtle)))
                    .child(
                        div()
                            .size(px(22.0))
                            .rounded(px(6.0))
                            .bg(alpha(tone, 0xe0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .when_some(tpl.icon, |b, icon| {
                                b.child(icon.render(12.0).text_color(rgb(0xffffff)))
                            }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .truncate()
                                    .child(tpl.title.clone()),
                            )
                            .when(!tpl.description.is_empty(), |col| {
                                col.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(rgb(p.text_muted))
                                        .truncate()
                                        .child(tpl.description.clone()),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.context_menu = None;
                        cx.emit(BlueprintEvent::AddNodeRequested {
                            template_kind: kind.clone(),
                            position: snap_to_grid(spawn_world),
                        });
                        cx.notify();
                    }))
            });

            Some(
                div()
                    .id("bp-context-menu")
                    .debug_selector(|| "bp-context-menu".into())
                    .absolute()
                    .left(px(mx))
                    .top(px(my))
                    .w(px(menu_w))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(if dark { rgb(p.panel) } else { rgb(p.surface) })
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .border_b_1()
                            .border_color(rgb(p.border))
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_muted))
                            .child("添加蓝图节点"),
                    )
                    .child(
                        div()
                            .id("bp-context-menu-list")
                            .max_h(px(268.0))
                            .overflow_y_scroll()
                            .p(px(5.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(items),
                    )
                    .into_any_element(),
            )
        });

        let hint = div()
            .absolute()
            .left(px(10.0))
            .bottom(px(10.0))
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(alpha(if dark { 0x0f1218 } else { p.surface }, 0xb8))
            .text_size(px(10.0))
            .text_color(rgb(p.text_muted))
            .child(if read_only {
                "拖拽平移 · 滚轮缩放 · 点击节点定位阶段"
            } else {
                "拖拽引脚连线 · Alt+点引脚断线 · 右键空白处添加节点 · Del 删除选中"
            });

        div()
            .id("blueprint-graph-root")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .overflow_hidden()
            .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, cx| {
                cx.stop_propagation();
                let dy = f32::from(event.delta.pixel_delta(px(24.0)).y);
                if dy.abs() > 0.05 {
                    let local = this.window_to_local(event.position);
                    let factor = (1.0 + dy * 0.0022).clamp(0.84, 1.18);
                    this.set_zoom_at(this.zoom * factor, local);
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    this.context_menu = None;
                    let local = this.window_to_local(event.position);
                    if let Some(edge_id) = this.find_edge_at(local) {
                        this.selected_edge = Some(edge_id);
                        if this.selected_node.is_some() {
                            this.selected_node = None;
                            cx.emit(BlueprintEvent::SelectNode(None));
                        }
                        cx.notify();
                        return;
                    }
                    this.selected_edge = None;
                    if this.selected_node.is_some() {
                        this.selected_node = None;
                        cx.emit(BlueprintEvent::SelectNode(None));
                    }
                    this.drag_mode = Some(DragMode::PanCanvas {
                        start_cursor: local,
                        start_pan: this.pan,
                        button: MouseButton::Left,
                        moved: false,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let local = this.window_to_local(event.position);
                    this.drag_mode = Some(DragMode::PanCanvas {
                        start_cursor: local,
                        start_pan: this.pan,
                        button: MouseButton::Right,
                        moved: false,
                    });
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.focus, cx);
                    let local = this.window_to_local(event.position);
                    this.drag_mode = Some(DragMode::PanCanvas {
                        start_cursor: local,
                        start_pan: this.pan,
                        button: MouseButton::Middle,
                        moved: false,
                    });
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                let local = this.window_to_local(event.position);
                if let Some(mode) = this.drag_mode.clone() {
                    match mode {
                        DragMode::PanCanvas {
                            start_cursor,
                            start_pan,
                            button,
                            moved,
                        } => {
                            let dx = local.0 - start_cursor.0;
                            let dy = local.1 - start_cursor.1;
                            let now_moved = moved || (dx * dx + dy * dy) > 16.0;
                            this.pan = (start_pan.0 + dx, start_pan.1 + dy);
                            this.drag_mode = Some(DragMode::PanCanvas {
                                start_cursor,
                                start_pan,
                                button,
                                moved: now_moved,
                            });
                            cx.notify();
                        }
                        DragMode::MoveNode {
                            node_id,
                            start_cursor_world,
                            start_node_pos,
                            moved,
                        } => {
                            let world = screen_to_world(local, this.pan, this.zoom);
                            let next = snap_to_grid((
                                start_node_pos.0 + (world.0 - start_cursor_world.0),
                                start_node_pos.1 + (world.1 - start_cursor_world.1),
                            ));
                            if let Some(node) = this.data.nodes.iter_mut().find(|n| n.id == node_id)
                                && node.position != next
                            {
                                node.position = next;
                                this.drag_mode = Some(DragMode::MoveNode {
                                    node_id,
                                    start_cursor_world,
                                    start_node_pos,
                                    moved: true,
                                });
                                cx.notify();
                            } else if !moved {
                                this.drag_mode = Some(DragMode::MoveNode {
                                    node_id,
                                    start_cursor_world,
                                    start_node_pos,
                                    moved: false,
                                });
                            }
                        }
                        DragMode::ConnectWire {
                            anchor_node,
                            anchor_pin,
                            anchor_dir,
                            kind,
                            anchor_world,
                            ..
                        } => {
                            let snap_target =
                                this.find_snap_pin(local, &anchor_node, &anchor_pin, anchor_dir);
                            this.drag_mode = Some(DragMode::ConnectWire {
                                anchor_node,
                                anchor_pin,
                                anchor_dir,
                                kind,
                                anchor_world,
                                cursor_local: local,
                                snap_target,
                            });
                            cx.notify();
                        }
                    }
                    return;
                }
                let hovered = this.find_edge_at(local);
                if hovered != this.hovered_edge {
                    this.hovered_edge = hovered;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(MouseButton::Left, cx)),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &MouseUpEvent, _, cx| {
                    let local = this.window_to_local(event.position);
                    let was_click = matches!(
                        this.drag_mode,
                        Some(DragMode::PanCanvas {
                            button: MouseButton::Right,
                            moved: false,
                            ..
                        })
                    );
                    this.finish_drag(MouseButton::Right, cx);
                    if was_click && !this.read_only && !this.templates.is_empty() {
                        let world = snap_to_grid(screen_to_world(local, this.pan, this.zoom));
                        this.context_menu = Some(ContextMenuState {
                            local_pos: local,
                            world_pos: world,
                        });
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|this, _, _, cx| this.finish_drag(MouseButton::Middle, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.finish_drag(MouseButton::Left, cx)),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        if this.drag_mode.take().is_some() || this.context_menu.take().is_some() {
                            cx.notify();
                            cx.stop_propagation();
                        }
                    }
                    "backspace" | "delete" if !this.read_only => {
                        if let Some(edge_id) = this.selected_edge.clone() {
                            this.remove_edge_by_id(&edge_id, cx);
                            cx.stop_propagation();
                        } else if let Some(node_id) = this.selected_node.clone() {
                            this.remove_node_by_id(&node_id, cx);
                            cx.stop_propagation();
                        }
                    }
                    "f" => {
                        this.fit_to_view(cx);
                        cx.stop_propagation();
                    }
                    _ => {}
                }
            }))
            .child(canvas::render_backdrop_and_wires(self, theme))
            .children(node_elements)
            .child(hud)
            .child(
                div()
                    .absolute()
                    .right(px(10.0))
                    .bottom(px(10.0))
                    .child(canvas::render_minimap(self, theme)),
            )
            .child(hint)
            .children(context_menu_el)
    }
}

impl BlueprintGraph {
    fn finish_drag(&mut self, button: MouseButton, cx: &mut Context<Self>) {
        let Some(mode) = self.drag_mode.take() else {
            return;
        };
        match mode {
            DragMode::PanCanvas { .. } => {
                let _ = button;
            }
            DragMode::MoveNode { node_id, moved, .. } => {
                if moved
                    && let Some(node) = self.data.nodes.iter().find(|n| n.id == node_id)
                {
                    cx.emit(BlueprintEvent::NodeMoved {
                        node_id,
                        position: node.position,
                    });
                }
            }
            DragMode::ConnectWire {
                anchor_node,
                anchor_pin,
                anchor_dir,
                snap_target,
                ..
            } => {
                if let Some((target_node, target_pin, _, _)) = snap_target {
                    let (from_node, from_pin, to_node, to_pin) = match anchor_dir {
                        PinDirection::Output => (anchor_node, anchor_pin, target_node, target_pin),
                        PinDirection::Input => (target_node, target_pin, anchor_node, anchor_pin),
                    };
                    self.commit_edge(from_node, from_pin, to_node, to_pin, cx);
                } else {
                    cx.notify();
                }
            }
        }
    }
}
