use super::*;

impl DataTable {
    pub(super) fn menu_element(&self, row: &TableRow, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let mut menu =
            crate::components::context_menu_surface_with_preferences("table-action-menu", theme, 180., cx)
                .absolute()
                .bottom(px(38.))
                .right_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    this.menu = None;
                    cx.notify();
                }));
        for (index, action) in row.actions.iter().enumerate() {
            let row_id = row.id.clone();
            let action_id = action.id.clone();
            let danger = action.danger;
            if danger && index > 0 {
                menu = menu.child(crate::components::menu_separator(theme));
            }
            let color = action.color.unwrap_or(if danger {
                theme.tokens().danger_hover
            } else {
                theme.palette().text
            });
            menu = menu.child(
                div()
                    .id(("table-menu-action", index))
                    .h(px(30.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(5.))
                    .text_size(px(13.))
                    .text_color(rgb(color))
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(rgb(if danger {
                                theme.tokens().danger_hover
                            } else {
                                theme.tokens().accent
                            }))
                            .text_color(rgb(0xffffff))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.focus, cx);
                        this.action(row_id.clone(), action_id.clone(), cx);
                    }))
                    .child(action.icon.render(14.).text_color(rgb(color)))
                    .child(action.label.clone()),
            );
        }
        menu.child(
            div()
                .absolute()
                .bottom(px(-5.))
                .right(px(10.))
                .text_size(px(12.))
                .text_color(rgb(theme.palette().surface))
                .child("▼"),
        )
    }
    pub(super) fn sync_list(&mut self, visible: &[usize], count: usize, cx: &mut Context<Self>) {
        if self.list_dirty {
            if self.scrollbar_drag.take().is_some() {
                self.row_list.scrollbar_drag_ended();
            }
            let old_top = self.row_list.logical_scroll_top();
            let anchor = self.list_row_ids.get(old_top.item_ix).cloned();
            let mut focus_handles = Vec::with_capacity(count);
            self.list_row_ids.clear();
            for &index in visible {
                let row = &self.rows[index];
                self.list_row_ids.push(row.id.clone());
                // Keep an edited row mounted when it leaves the viewport so IME,
                // selection, and keyboard focus survive manual scrolling.
                let editable = row.cells.iter().any(|cell| {
                    matches!(
                        cell.content,
                        CellContent::Editor(_) | CellContent::Custom(_)
                    )
                });
                focus_handles.push(editable.then(|| {
                    self.row_focus
                        .entry(row.id.clone())
                        .or_insert_with(|| cx.focus_handle())
                        .clone()
                }));
            }
            focus_handles.resize(count, None);
            self.row_list
                .splice_focusable(0..self.row_list.item_count(), focus_handles);
            self.row_list
                .clone()
                .with_uniform_item_height(px(if self.compact { 34. } else { 53. }));
            self.list_width.set(px(-1.));
            let top = if self.reset_scroll {
                gpui::ListOffset::default()
            } else {
                gpui::ListOffset {
                    item_ix: anchor
                        .and_then(|id| self.list_row_ids.iter().position(|row| *row == id))
                        .unwrap_or(old_top.item_ix)
                        .min(count.saturating_sub(1)),
                    offset_in_item: old_top.offset_in_item,
                }
            };
            self.row_list.scroll_to(top);
            self.list_dirty = false;
            self.reset_scroll = false;
        }
        if let Some(index) = self.pending_reveal.take() {
            self.row_list.scroll_to_reveal_item(index);
        }
    }

    pub(super) fn render_empty(&self, theme: ThemePreset) -> gpui::AnyElement {
        let palette = theme.palette();
        let search_label: SharedString = "没有匹配的记录".into();
        let label = if self.search_query.is_empty() {
            self.empty_row_label.as_ref()
        } else {
            Some(&search_label)
        };
        let empty = if let Some(label) = label {
            div()
                .w_full()
                .h(px(if self.compact { 34. } else { 53. }))
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(px(if self.compact { 8. } else { 12. }))
                .text_size(px(13.))
                .text_color(rgb(palette.text_muted))
                .child(div().min_w_0().truncate().child(label.clone()))
        } else {
            div()
                .w_full()
                .when(self.fill_height, |d| d.flex_1())
                .min_h(px(120.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(rgb(palette.text_muted))
                .child("暂无数据")
        };
        empty
            .debug_selector(|| "table-empty-state".into())
            .into_any_element()
    }

    pub(super) fn render_row(&self, index: usize, has_next: bool, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let row = &self.rows[index];
        let row_id = row.id.clone();
        let hover_id = row.id.clone();
        let selected = self.selected.contains(&row.id);
        let document = self.document;
        let mut element = div()
            .id(row.id.clone())
            .w_full()
            .group(row.id.clone())
            .when_some(self.row_focus.get(&row.id), |row, focus| {
                row.track_focus(focus)
            })
            .flex()
            .items_center()
            .min_h(px(if self.compact { 34. } else { 53. }))
            .flex_shrink_0()
            .bg(if selected {
                rgb(theme.palette().accent_tint)
            } else {
                rgba(0xffffff00)
            })
            .cursor_pointer()
            .hover({
                let hover_bg = theme.tokens().surface_hover;
                move |style| {
                    if selected {
                        style
                    } else {
                        style.bg(rgb(hover_bg))
                    }
                }
            })
            .on_hover(cx.listener(move |this, hovered, _, cx| {
                if this.document {
                    return;
                }
                let previous = this.hovered.clone();
                if *hovered {
                    this.hovered = Some(hover_id.clone());
                } else if this.hovered.as_ref() == Some(&hover_id) {
                    this.hovered = None;
                }
                if previous != this.hovered {
                    cx.notify();
                }
            }))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if document {
                        return;
                    }
                    window.focus(&this.focus, cx);
                    let modifiers = event.modifiers();
                    this.select(
                        row_id.clone(),
                        modifiers.platform || modifiers.control,
                        modifiers.shift,
                        cx,
                    );
                }),
            );
        if has_next {
            element = element
                .border_b_1()
                .border_color(rgb(theme.tokens().border_subtle));
        }
        for (cell_index, column) in self.columns.iter().enumerate() {
            let mut cell = column
                .container(self.compact)
                .id(SharedString::from(format!(
                    "table-cell-{index}-{cell_index}"
                )))
                .py(px(if self.compact { 4. } else { 9. }));
            if let Some(content) = row.cells.get(cell_index) {
                let raw_value = content.text.clone();
                let col_label = column.label.clone();
                let ctx_row_id = row.id.clone();
                if raw_value.chars().count() > 20 || raw_value.contains('\n') {
                    let preview_value = raw_value.clone();
                    cell = cell.tooltip(move |_, cx| {
                        let formatted = format_cell_preview(&preview_value);
                        cx.new(|_| CellTooltip(formatted, theme)).into()
                    });
                }
                cell = cell
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |_, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            cx.emit(TableEvent::CellContextMenu {
                                row_id: ctx_row_id.clone(),
                                row_index: index,
                                column_index: cell_index,
                                column_label: col_label.clone(),
                                value: raw_value.clone(),
                                position: event.position,
                            });
                        }),
                    )
                    .child(content.render(theme, &self.search_query, cx));
            } else {
                cell = cell.child("—");
            }
            element = element.child(cell);
        }
        if !self.document {
            element = element.child(
                div()
                    .w(px(80.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .child(self.row_actions(row, cx)),
            );
        }
        element.into_any_element()
    }

    pub(super) fn render_add_row(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let label = self.add_row_label.as_ref().unwrap();
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let palette = theme.palette();
        div()
            .id("table-add-row")
            .debug_selector(|| "table-add-row".into())
            .focusable()
            .w_full()
            .h(px(if self.compact { 34. } else { 44. }))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(if self.compact { 8. } else { 12. }))
            .border_t_1()
            .border_color(rgb(palette.border))
            .text_size(px(12.))
            .text_color(rgb(palette.accent))
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(palette.accent_tint)))
            .on_click(cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.adding_row = true;
                cx.emit(TableEvent::AddRow);
            }))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" || event.keystroke.key == "space" {
                    cx.stop_propagation();
                    this.adding_row = true;
                    cx.emit(TableEvent::AddRow);
                }
            }))
            .child(Icon::Plus.render(12.))
            .child(label.clone())
            .into_any_element()
    }

    pub(super) fn render_item(
        &self,
        position: usize,
        visible: &[usize],
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        if visible.is_empty() && position == 0 {
            self.render_empty(crate::theme::resolve_theme(self.theme, cx))
        } else {
            self.render_row(visible[position], position + 1 < visible.len(), cx)
        }
    }

    pub(super) fn render_scrollbar(&self, theme: ThemePreset) -> impl IntoElement {
        let state = self.row_list.clone();
        let layout_state = state.clone();
        let drag = self.scrollbar_drag.clone();
        let dark = theme.is_dark();
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(12.))
            .debug_selector(|| "table-scrollbar".into())
            .child(
                gpui::canvas(
                    move |bounds, window, _| {
                        let maximum = layout_state.max_offset_for_scrollbar().y;
                        if maximum <= px(0.) || bounds.size.height <= px(0.) {
                            return None;
                        }
                        let track = bounds.inset(px(2.));
                        let height = (track.size.height
                            * (bounds.size.height / (bounds.size.height + maximum)))
                            .max(px(24.))
                            .min(track.size.height);
                        let travel = track.size.height - height;
                        let offset = -layout_state.scroll_px_offset_for_scrollbar().y;
                        let top = track.top() + travel * (offset / maximum).clamp(0., 1.);
                        let thumb = gpui::Bounds::new(
                            gpui::point(bounds.right() - px(8.), top),
                            gpui::size(px(5.), height),
                        );
                        let hitbox = window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal);
                        Some((hitbox, thumb, track, maximum, travel))
                    },
                    move |_, geometry, window, _| {
                        let Some((hitbox, thumb, track, maximum, travel)) = geometry else {
                            return;
                        };
                        window.paint_quad(gpui::quad(
                            thumb,
                            px(3.),
                            rgba(if dark { 0xffffff55 } else { 0x00000033 }),
                            px(0.),
                            rgba(0),
                            gpui::BorderStyle::default(),
                        ));
                        window.set_cursor_style(gpui::CursorStyle::Arrow, &hitbox);
                        let down_state = state.clone();
                        let down_drag = drag.clone();
                        window.on_mouse_event(
                            move |event: &gpui::MouseDownEvent, phase, window, cx| {
                                if phase != gpui::DispatchPhase::Bubble
                                    || event.button != MouseButton::Left
                                    || !hitbox.is_hovered(window)
                                {
                                    return;
                                }
                                cx.stop_propagation();
                                window.prevent_default();
                                down_state.scrollbar_drag_started();
                                let grab = if thumb.contains(&event.position) {
                                    event.position.y - thumb.top()
                                } else {
                                    thumb.size.height / 2.
                                };
                                down_drag.set(Some(grab));
                                Self::scrollbar_position(
                                    &down_state,
                                    event.position.y - grab - track.top(),
                                    travel,
                                    maximum,
                                );
                                window.refresh();
                            },
                        );
                        let move_state = state.clone();
                        let move_drag = drag.clone();
                        window.on_mouse_event(
                            move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                                if phase != gpui::DispatchPhase::Capture {
                                    return;
                                }
                                if let Some(grab) = move_drag.get() {
                                    if !event.dragging() {
                                        move_drag.set(None);
                                        move_state.scrollbar_drag_ended();
                                    } else {
                                        Self::scrollbar_position(
                                            &move_state,
                                            event.position.y - grab - track.top(),
                                            travel,
                                            maximum,
                                        );
                                        cx.stop_propagation();
                                    }
                                    window.refresh();
                                }
                            },
                        );
                        let up_state = state.clone();
                        let up_drag = drag.clone();
                        window.on_mouse_event(
                            move |event: &gpui::MouseUpEvent, phase, window, cx| {
                                if phase == gpui::DispatchPhase::Capture
                                    && event.button == MouseButton::Left
                                    && up_drag.take().is_some()
                                {
                                    up_state.scrollbar_drag_ended();
                                    cx.stop_propagation();
                                    window.refresh();
                                }
                            },
                        );
                    },
                )
                .size_full(),
            )
    }

    pub(super) fn scrollbar_position(
        state: &gpui::ListState,
        position: gpui::Pixels,
        travel: gpui::Pixels,
        maximum: gpui::Pixels,
    ) {
        let ratio = if travel > px(0.) {
            (position / travel).clamp(0., 1.)
        } else {
            0.
        };
        if ratio >= 1. {
            state.scroll_to_end();
        } else {
            state.set_offset_from_scrollbar(gpui::point(px(0.), -maximum * ratio));
        }
    }

    pub(super) fn row_actions(&self, row: &TableRow, cx: &mut Context<Self>) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let visible = self.hovered.as_ref() == Some(&row.id)
            || self.selected.contains(&row.id)
            || self.menu.as_ref() == Some(&row.id);
        let mut actions = div()
            .relative()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(4.));
        if let Some(action) = &row.primary {
            let row_id = row.id.clone();
            let action_id = action.id.clone();
            actions =
                actions.child(
                    div()
                        .id((row.id.clone(), 0usize))
                        .size(px(24.))
                        .rounded(px(5.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(if visible { 1. } else { 0. })
                        .cursor_pointer()
                        .hover(move |style| style.bg(rgb(theme.palette().surface_subtle)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.stop_propagation()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.focus, cx);
                            this.action(row_id.clone(), action_id.clone(), cx);
                        }))
                        .child(action.icon.render(12.).text_color(rgb(
                            action.color.unwrap_or(theme.tokens().text_secondary),
                        ))),
                );
        }
        if !row.actions.is_empty() {
            let row_id = row.id.clone();
            let mut trigger = div()
                .id((row.id.clone(), 1usize))
                .relative()
                .size(px(24.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(theme.palette().surface_subtle)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus, cx);
                    this.menu = if this.menu.as_ref() == Some(&row_id) {
                        None
                    } else {
                        Some(row_id.clone())
                    };
                    cx.notify();
                }))
                .child(
                    Icon::More
                        .render(12.)
                        .opacity(if visible { 1. } else { 0. }),
                );
            if self.menu.as_ref() == Some(&row.id) {
                trigger = trigger.child(deferred(self.menu_element(row, cx)).with_priority(20));
            }
            actions = actions.child(trigger);
        }
        actions
    }
}

pub(super) fn table_wheel_guard(horizontal_scroll: &gpui::ScrollHandle) -> impl IntoElement {
    let h_scroll = horizontal_scroll.clone();
    gpui::canvas(
        |bounds, window, _| window.insert_hitbox(bounds, gpui::HitboxBehavior::Normal),
        move |_, hitbox: gpui::Hitbox, window, _| {
            let view = window.current_view();
            window.on_mouse_event(move |event: &gpui::ScrollWheelEvent, phase, window, cx| {
                if phase != gpui::DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                    return;
                }
                if event.modifiers.shift {
                    let delta = event.delta.pixel_delta(px(20.));
                    let dx = if delta.x != px(0.) { delta.x } else { delta.y };
                    let max_x = h_scroll.max_offset().x;
                    if max_x > px(0.) && dx != px(0.) {
                        let offset = h_scroll.offset();
                        let next_x = (offset.x + dx).clamp(-max_x, px(0.));
                        if next_x != offset.x {
                            h_scroll.set_offset(gpui::point(next_x, offset.y));
                            cx.notify(view);
                        }
                    }
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}
