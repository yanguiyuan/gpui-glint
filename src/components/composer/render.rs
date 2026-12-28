use super::*;

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        self.editor
            .update(cx, |editor, cx| editor.set_theme(theme, cx));
        if let Some((_, editor)) = &self.queue_editor {
            editor.update(cx, |editor, cx| editor.set_theme(theme, cx));
        }
        let p = theme.palette();
        let dark = theme.is_dark();
        let sendable = self.sendable(cx);

        let chip_button = |chip: &ComposerChip, cx: &mut Context<Self>| {
            let selection = self
                .chip_values
                .get(&chip.id)
                .cloned()
                .or_else(|| chip.default_selected.clone())
                .or_else(|| chip.options.first().map(|option| option.value.clone()));
            let selected_option = selection
                .as_ref()
                .and_then(|value| chip.options.iter().find(|option| &option.value == value));
            let full_label: Option<SharedString> = selected_option.map(|option| {
                if let Some(group) = &option.group {
                    format!("{group} · {}", option.label).into()
                } else {
                    option.label.clone()
                }
            });
            let selected_label = selected_option.map(|option| {
                if let Some(chip_label) = &option.chip_label {
                    chip_label.clone()
                } else if let Some(group) = &option.group {
                    format!("{group} · {}", option.label).into()
                } else {
                    option.label.clone()
                }
            });
            let is_menu_open = self.open_chip.as_ref() == Some(&chip.id);
            let tint = chip
                .tint
                .map(|c| theme.tokens().resolve(c))
                .or_else(|| chip.active.then_some(p.accent));
            let active = chip.active;
            let mut chip_element = div()
                .id(SharedString::from(format!(
                    "glass-composer-chip-{}",
                    chip.id
                )))
                .debug_selector({
                    let id = chip.id.clone();
                    move || format!("composer-chip:{id}")
                })
                .relative()
                .h(px(26.))
                .px(px(8.))
                .min_w_0()
                .max_w(px(220.))
                .flex_shrink_1()
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(7.))
                .text_size(px(12.))
                .text_color(rgb(tint.unwrap_or(p.text_muted)))
                .when(active, |el| el.bg(rgb(p.accent_tint)))
                .cursor_pointer()
                .hover(move |style| {
                    style.bg(if active {
                        rgb(theme.tokens().accent_tint_hover)
                    } else if dark {
                        rgba(0xffffff14)
                    } else {
                        rgb(p.surface_subtle)
                    })
                })
                .on_click({
                    let id = chip.id.clone();
                    cx.listener(move |this, _, _, cx| {
                        let opens_context = this.context_trigger.as_ref() == Some(&id)
                            && !this.context_sections.is_empty();
                        let has_options = this
                            .chips
                            .iter()
                            .chain(this.menu_chips.iter())
                            .find(|c| c.id == id)
                            .is_some_and(|c| !c.options.is_empty());
                        if opens_context {
                            if this.context_open {
                                this.context_open = false;
                            } else {
                                this.open_context_panel(cx);
                            }
                        } else if has_options {
                            if this.open_chip.as_ref() == Some(&id) {
                                this.open_chip = None;
                                this.chip_menu_category = None;
                            } else {
                                this.open_chip = Some(id.clone());
                                this.chip_menu_category = None;
                                this.context_open = false;
                            }
                        } else {
                            cx.emit(ComposerEvent::ChipClicked(id.clone()));
                        }
                        cx.notify();
                    })
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    // Keep panel / menu outside-click handlers from seeing the
                    // trigger click, which would immediately close again.
                    cx.stop_propagation();
                });
            if let Some(avatar) = selection
                .as_ref()
                .and_then(|value| chip.option_avatars.get(value))
            {
                chip_element = chip_element.child(avatar.clone().size(18.).theme(theme));
            } else if let Some(icon) = chip.icon {
                chip_element = chip_element.child(icon.render(14.).flex_shrink_0());
            }
            let chip_label = selected_label.or_else(|| chip.label.clone());
            if let Some(label) = &chip_label {
                chip_element =
                    chip_element.child(div().min_w_0().text_ellipsis().child(label.clone()));
            }
            if chip.chevron {
                chip_element = chip_element.child(Icon::disclosure(
                    11.,
                    is_menu_open
                        || (self.context_open && self.context_trigger.as_ref() == Some(&chip.id)),
                ));
            }
            if is_menu_open {
                chip_element = chip_element.child(self.chip_menu(chip, selection, window, cx));
                chip_element.into_any_element()
            } else if let Some(full) = full_label.filter(|full| Some(full) != chip_label.as_ref()) {
                crate::components::Tooltip::new(chip_element, full)
                    .theme(theme)
                    .render(cx)
                    .min_w_0()
                    .flex_shrink_1()
                    .into_any_element()
            } else {
                chip_element.into_any_element()
            }
        };

        let stopping = self.busy && self.stop_on_busy && (!self.managed_queue || !sendable);
        let send_button = div()
            .id("glass-composer-send")
            .size(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .cursor_pointer()
            .bg(rgb(if stopping {
                theme.tokens().danger
            } else if sendable {
                p.accent
            } else {
                p.surface_subtle
            }))
            .text_color(rgb(if stopping || sendable {
                theme.tokens().text_on_accent
            } else {
                p.text_muted
            }))
            .when(stopping || sendable, |button| {
                button.hover(move |style| style.opacity(0.88))
            })
            .debug_selector(|| "composer-send-or-stop".into())
            .on_click(cx.listener(|this, _, _, cx| {
                if this.busy && this.stop_on_busy && (!this.managed_queue || !this.sendable(cx)) {
                    cx.emit(ComposerEvent::StopRequested);
                } else {
                    this.submit(cx);
                }
            }))
            .child(if stopping {
                div()
                    .size(px(9.))
                    .rounded(px(1.))
                    .bg(rgb(theme.tokens().text_on_accent))
                    .into_any_element()
            } else {
                Icon::ArrowUp.render(16.).into_any_element()
            });
        let send_button = crate::components::Tooltip::new(
            send_button,
            if stopping {
                "停止生成"
            } else {
                "发送消息"
            },
        )
        .theme(theme)
        .render(cx);

        let mut bar = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(1.5))
            .px(px(10.))
            .pb(px(10.))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .gap(px(1.5))
                    .children(self.chips.iter().map(|chip| chip_button(chip, cx))),
            )
            .child(div().flex_1());
        if self.busy {
            bar = bar.child(div().flex_shrink_0().text_color(rgb(p.accent)).child(
                Icon::Spinner.render(14.).with_animation(
                    "glass-composer-spinner",
                    Animation::new(std::time::Duration::from_millis(900)).repeat(),
                    |spinner, delta| {
                        spinner.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::TAU * delta,
                        )))
                    },
                ),
            ));
        }
        if let Some(usage) = self.context_usage {
            let tokens = theme.tokens();
            let ratio = usage.ratio();
            let is_unknown = matches!(usage, ComposerContextState::Unknown { .. });
            let arc_color = if ratio >= 0.90 {
                tokens.danger
            } else if ratio >= 0.75 {
                tokens.warning
            } else {
                p.accent
            };
            let ring = div()
                .id("composer-context-usage")
                .debug_selector(|| "composer-context-usage".into())
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            let center = bounds.center();
                            let radius = f32::from(bounds.size.width) / 2. - 1.5;
                            if is_unknown {
                                let dashes = 8usize;
                                let gap_rad = 0.28_f32;
                                let span = std::f32::consts::TAU / dashes as f32;
                                for dash in 0..dashes {
                                    let a0 = -std::f32::consts::FRAC_PI_2 + dash as f32 * span;
                                    let a1 = a0 + (span - gap_rad).max(0.1);
                                    let mut path = gpui::PathBuilder::stroke(px(2.2));
                                    for step in 0..=4 {
                                        let angle = a0 + (a1 - a0) * step as f32 / 4.;
                                        let pt = point(
                                            center.x + px(radius * angle.cos()),
                                            center.y + px(radius * angle.sin()),
                                        );
                                        if step == 0 {
                                            path.move_to(pt);
                                        } else {
                                            path.line_to(pt);
                                        }
                                    }
                                    if let Ok(path) = path.build() {
                                        window.paint_path(path, rgb(p.text_muted));
                                    }
                                }
                                return;
                            }
                            for (fraction, color) in [(1., p.border), (ratio, arc_color)] {
                                if fraction <= 0. {
                                    continue;
                                }
                                let steps = (64. * fraction).ceil().max(1.) as usize;
                                let mut path = gpui::PathBuilder::stroke(px(2.5));
                                for step in 0..=steps {
                                    let angle = -std::f32::consts::FRAC_PI_2
                                        + std::f32::consts::TAU * fraction * step as f32
                                            / steps as f32;
                                    let point = point(
                                        center.x + px(radius * angle.cos()),
                                        center.y + px(radius * angle.sin()),
                                    );
                                    if step == 0 {
                                        path.move_to(point);
                                    } else {
                                        path.line_to(point);
                                    }
                                }
                                if let Ok(path) = path.build() {
                                    window.paint_path(path, rgb(color));
                                }
                            }
                        },
                    )
                    .size(px(16.)),
                );
            bar = bar.child(
                crate::components::Tooltip::new(ring, usage.label())
                    .theme(theme)
                    .render(cx),
            );
        }
        if self.managed_queue && self.busy && self.stop_on_busy && sendable {
            let stop_button = div()
                .id("composer-stop-current")
                .debug_selector(|| "composer-stop-current".into())
                .size(px(28.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(rgb(theme.tokens().danger))
                .cursor_pointer()
                .child(div().size(px(9.)).rounded(px(1.)).bg(rgb(theme.tokens().text_on_accent)))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::StopRequested)));
            bar = bar.child(
                crate::components::Tooltip::new(stop_button, "停止当前回复")
                    .theme(theme)
                    .render(cx),
            );
        }
        bar = bar
            .children(
                self.menu_chips
                    .iter()
                    .filter(|chip| !self.hidden_menu_chips.contains(&chip.id))
                    .map(|chip| chip_button(chip, cx)),
            )
            .child(send_button);

        let editor_scroll = div()
            .id("glass-composer-editor-scroll")
            .flex_1()
            .min_h_0()
            .max_h(px(8. * f32::from(self.editor.read(cx).line_height())))
            .overflow_y_scroll()
            .px(px(13.))
            .pt(px(11.))
            .pb(px(4.))
            .child(self.editor.clone());

        let liquid = theme.is_liquid_glass();
        let mut card = crate::components::ThemeSurfaceExt::glass_overlay(
            div().relative().w_full().min_w_0().flex().flex_col(),
            theme,
            crate::components::OverlaySurface::Composer,
            crate::desktop::reduce_transparency(cx),
        )
        .shadow(if liquid {
            vec![
                BoxShadow {
                    inset: false,
                    color: gpui::rgb_to_hsla(rgba(theme.glass_shadow_color())),
                    offset: point(px(0.), px(6.)),
                    blur_radius: px(22.),
                    spread_radius: px(-6.),
                },
                BoxShadow {
                    inset: true,
                    color: gpui::rgb_to_hsla(rgba(theme.glass_rim_highlight())),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(1.),
                    spread_radius: px(0.),
                },
            ]
        } else {
            vec![BoxShadow {
                inset: false,
                color: gpui::rgb_to_hsla(rgba(if dark { 0x0000002e } else { 0x00000014 })),
                offset: point(px(0.), px(if dark { 6. } else { 3. })),
                blur_radius: px(if dark { 20. } else { 14. }),
                spread_radius: px(if dark { -6. } else { -4. }),
            }]
        });
        let mut todo_panel = None;
        if self.context_open {
            card = card.child(self.context_panel_element(cx));
        } else if !self.todos.is_empty() {
            let weak = cx.entity().downgrade();
            let panel = crate::components::TodoList::new(self.todos.clone())
                .expanded(self.todos_expanded)
                .theme(theme)
                .on_toggle(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        this.todos_expanded = !this.todos_expanded;
                        cx.notify();
                    });
                })
                .render();
            todo_panel = Some(
                deferred(
                    div()
                        .id("glass-composer-todo-panel")
                        .debug_selector(|| "glass-composer-todo-panel".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(relative(1.))
                        .mb(px(8.))
                        .shadow_lg()
                        .occlude()
                        .child(panel),
                )
                .into_any_element(),
            );
        }
        let card = card
            .when(!self.attachments.is_empty(), |card| {
                card.child(self.attachments_element(cx))
            })
            .child(editor_scroll)
            .child(bar);

        let root = div()
            .id("glass-composer")
            .relative()
            .key_context("GlassComposer")
            .track_focus(&self.focus)
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(6.))
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                if this.context_open {
                    if !this.editor.read(cx).is_composing() {
                        this.accept_context_selection(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }
                if this
                    .queue_editor
                    .as_ref()
                    .is_some_and(|(_, editor)| editor.focus_handle(cx).is_focused(window))
                {
                    this.save_queue_edit(cx);
                } else {
                    this.submit(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::components::prompt_editor::Up, _, cx| {
                if this.context_open && !this.editor.read(cx).is_composing() {
                    this.move_context_selection(true, cx);
                } else {
                    cx.propagate();
                }
            }))
            .capture_action(cx.listener(|this, _: &crate::components::prompt_editor::Down, _, cx| {
                if this.context_open && !this.editor.read(cx).is_composing() {
                    this.move_context_selection(false, cx);
                } else {
                    cx.propagate();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if this
                        .queue_editor
                        .as_ref()
                        .is_some_and(|(_, editor)| editor.focus_handle(cx).is_focused(window))
                    {
                        this.cancel_queue_edit(cx);
                        window.focus(&this.editor.focus_handle(cx), cx);
                        cx.stop_propagation();
                        return;
                    }
                    let mut closed = this.context_open;
                    this.context_open = false;
                    if this.open_chip.take().is_some() {
                        closed = true;
                    }
                    if closed {
                        cx.notify();
                    }
                }
            }));

        let mut queue_rows = div()
            .id("composer-queue-list")
            .max_h(px(180.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.));
        let mut has_queue = false;
        if let Some(scope) = self.queue_scope.clone().filter(|_| self.managed_queue) {
            let count = self
                .queue
                .iter()
                .filter(|item| item.scope.as_ref() == Some(&scope))
                .count();
            let reason = self.paused_queues.get(&scope);
            let paused = reason.is_some();
            if count > 0 && (paused || self.busy) {
                let summary = match reason {
                    Some(reason) => format!("已暂停 · {count} 条待发送 · {reason}"),
                    None => format!("{count} 条待发送"),
                };
                queue_rows = queue_rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .text_size(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(p.text_muted))
                                .child(summary),
                        )
                        .when(paused && !self.busy && self.queue_editor.is_none(), |row| {
                            let scope = scope.clone();
                            row.child(
                                div()
                                    .id("composer-queue-take")
                                    .debug_selector(|| "composer-queue-take".into())
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(6.))
                                    .text_color(rgb(p.text))
                                    .hover(|style| style.bg(rgb(p.surface_subtle)))
                                    .child("取回首条")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.take_queue_head(&scope, cx)
                                    })),
                            )
                        })
                        .when(!paused || self.queue_editor.is_none(), |row| {
                            row.child(
                                div()
                                    .id("composer-queue-toggle")
                                    .debug_selector(|| "composer-queue-toggle".into())
                                    .cursor_pointer()
                                    .px_2()
                                    .py_1()
                                    .rounded(px(6.))
                                    .text_color(rgb(p.accent))
                                    .hover(|style| style.bg(rgb(p.surface_subtle)))
                                    .child(if paused {
                                        "继续队列"
                                    } else {
                                        "暂停队列"
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if paused {
                                            this.resume_queue(&scope, cx);
                                        } else {
                                            this.pause_scoped_queue(&scope, "手动暂停", cx);
                                        }
                                    })),
                            )
                        }),
                );
            }
        }
        let mut position = 0;
        for (index, submission) in self.queue.iter().enumerate() {
            if submission.scope != self.queue_scope {
                continue;
            }
            has_queue = true;
            position += 1;
            let entry_id = submission.id;
            let owner = cx.entity_id();
            let row = div()
                .id(("composer-queue-row", entry_id as usize))
                .w_full()
                .flex()
                .items_center()
                .gap(px(9.))
                .px(px(12.))
                .py(px(11.))
                .rounded(px(14.))
                .bg(if dark { rgba(0xffffff0a) } else { rgb(p.panel) })
                .drag_over::<QueueDrag>(move |style, drag, _, _| {
                    if drag.owner == owner && drag.id != entry_id {
                        style.bg(rgb(p.accent_tint))
                    } else {
                        style
                    }
                })
                .on_drop(cx.listener(move |this, drag: &QueueDrag, _, cx| {
                    if drag.owner == cx.entity_id() {
                        this.queue_move(drag.id, entry_id, cx);
                    }
                }))
                .child(
                    div()
                        .id(("composer-queue-grip", entry_id as usize))
                        .flex_shrink_0()
                        .p(px(2.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .text_color(rgb(p.text_muted))
                        .hover(move |style| style.text_color(rgb(p.text)).bg(rgb(p.surface_subtle)))
                        .on_drag(
                            QueueDrag {
                                owner,
                                id: entry_id,
                                label: submission.text.chars().take(48).collect::<String>().into(),
                                theme,
                            },
                            |drag, _, _, cx| cx.new(|_| drag.clone()),
                        )
                        .child(Icon::Grip.render(14.)),
                )
                .child(
                    if let Some((_, editor)) = self
                        .queue_editor
                        .as_ref()
                        .filter(|(id, _)| *id == submission.id)
                    {
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .id(("queue-editor", submission.id))
                                    .max_h(px(140.))
                                    .overflow_y_scroll()
                                    .child(editor.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        crate::components::Button::new("保存到队列")
                                            .size(crate::components::ButtonSize::Mini)
                                            .theme(theme)
                                            .render()
                                            .debug_selector(|| "composer-queue-edit-save".into())
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_queue_edit(cx)
                                            })),
                                    )
                                    .child(
                                        crate::components::Button::new("取消编辑")
                                            .size(crate::components::ButtonSize::Mini)
                                            .kind(crate::components::ButtonKind::Plain)
                                            .theme(theme)
                                            .render()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.cancel_queue_edit(cx)
                                            })),
                                    ),
                            )
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .text_color(rgb(p.text))
                            .when(!submission.images.is_empty(), |row| {
                                row.child(format!("[{} 张图片] ", submission.images.len()))
                            })
                            .child(if let Some(label) = &submission.label {
                                format!("排队 {position} · {label} · {}", submission.text)
                            } else {
                                submission.text.to_string()
                            })
                    },
                )
                .when(!self.managed_queue, |row| {
                    row.child(
                        div()
                            .id(SharedString::from(format!(
                                "glass-composer-queue-now-{index}"
                            )))
                            .h(px(26.))
                            .px(px(8.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(7.))
                            .text_size(px(12.))
                            .text_color(rgb(p.text_muted))
                            .cursor_pointer()
                            .hover(move |style| {
                                style.bg(if dark {
                                    rgba(0xffffff14)
                                } else {
                                    rgb(p.surface_subtle)
                                })
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.queue_submit_now(index, cx);
                            }))
                            .child(Icon::ArrowUp.render(12.))
                            .child("立即"),
                    )
                })
                .when(self.queue_editor.is_none(), |row| {
                    row.child(
                        icon_action(
                            SharedString::from(format!("glass-composer-queue-edit-{index}")),
                            Icon::Pencil,
                            p,
                            dark,
                        )
                        .debug_selector(move || format!("composer-queue-edit-{}", submission.id))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.queue_edit(index, cx);
                                if let Some((_, editor)) = &this.queue_editor {
                                    window.focus(&editor.focus_handle(cx), cx);
                                }
                            },
                        )),
                    )
                })
                .when(
                    self.managed_queue
                        && self.busy
                        && self
                            .queue_editor
                            .as_ref()
                            .is_none_or(|(id, _)| *id != submission.id),
                    |row| {
                        let id = submission.id;
                        let submission = submission.submission.clone();
                        row.child(
                            div()
                                .id(SharedString::from(format!("composer-queue-steer-{id}")))
                                .debug_selector(move || format!("composer-queue-steer-{id}"))
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_2()
                                .py_1()
                                .rounded(px(6.))
                                .cursor_pointer()
                                .text_color(rgb(p.accent))
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .child(Icon::Workflow.render(14.))
                                .child("引导")
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(ComposerEvent::QueueSteerRequested {
                                        id,
                                        submission: submission.clone(),
                                    })
                                })),
                        )
                    },
                )
                .child(
                    icon_action(
                        SharedString::from(format!("glass-composer-queue-remove-{index}")),
                        Icon::Trash,
                        p,
                        dark,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.queue_remove(index, cx);
                    })),
                );
            queue_rows = queue_rows.child(row);
        }

        root.when(has_queue, |root| root.child(queue_rows))
            .child(card)
            .children(todo_panel)
    }
}

impl Composer {
    /// Builds the option menu for a select-style chip, anchored above it.
    pub(super) fn chip_menu(
        &self,
        chip: &ComposerChip,
        selection: Option<SharedString>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let dark = theme.is_dark();
        let style = window.text_style();
        let font = style.font();
        let options_hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            font.hash(&mut hasher);
            chip.options.len().hash(&mut hasher);
            for option in &chip.options {
                option.label.hash(&mut hasher);
                option.group.hash(&mut hasher);
            }
            hasher.finish()
        };
        let cached_width = self
            .chip_menu_widths
            .borrow()
            .get(&chip.id)
            .and_then(|(hash, width)| (*hash == options_hash).then_some(*width));
        let label_width = if let Some(width) = cached_width {
            width
        } else {
            let mut last_group: Option<&SharedString> = None;
            let width = chip
                .options
                .iter()
                .map(|option| {
                    let run = gpui::TextRun {
                        len: option.label.len(),
                        font: font.clone(),
                        color: style.color,
                        letter_spacing: None,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let w = f32::from(
                        window
                            .text_system()
                            .shape_line(option.label.clone(), px(13.), &[run], None)
                            .width,
                    );
                    if let Some(group) = &option.group {
                        if last_group != Some(group) {
                            last_group = Some(group);
                            let run_g = gpui::TextRun {
                                len: group.len(),
                                font: font.clone(),
                                color: style.color,
                                letter_spacing: None,
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let wg = f32::from(
                                window
                                    .text_system()
                                    .shape_line(group.clone(), px(11.), &[run_g], None)
                                    .width,
                            );
                            w.max(wg)
                        } else {
                            w
                        }
                    } else {
                        last_group = None;
                        w
                    }
                })
                .fold(0_f32, f32::max);
            self.chip_menu_widths
                .borrow_mut()
                .insert(chip.id.clone(), (options_hash, width));
            width
        };
        let avatar_width = if chip.option_avatars.is_empty() {
            0.
        } else {
            28.
        };
        let has_badges = chip.options.iter().any(|o| o.badge.is_some());
        let badge_width = if has_badges { 62. } else { 0. };
        let menu_width = (label_width + 58. + avatar_width + badge_width)
            .clamp(210., 350.)
            .min((f32::from(window.viewport_size().width) - 32.).max(140.));

        let mut categories: Vec<SharedString> = Vec::new();
        for option in &chip.options {
            if let Some(cat) = &option.category
                && !categories.contains(cat)
            {
                categories.push(cat.clone());
            }
        }
        let show_category_tabs = categories.len() >= 2;
        let active_category = self
            .chip_menu_category
            .as_ref()
            .filter(|cat| categories.contains(cat))
            .cloned();

        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        let mut current_group: Option<SharedString> = None;
        let mut group_index = 0;

        for (index, option) in chip.options.iter().enumerate() {
            if let Some(filter) = &active_category
                && option.category.as_ref() != Some(filter)
            {
                continue;
            }
            if let Some(group) = &option.group {
                let is_new_group = match &current_group {
                    Some(prev) => prev != group,
                    None => true,
                };
                if is_new_group {
                    current_group = Some(group.clone());
                    let is_first_group = group_index == 0;
                    group_index += 1;
                    rows.push(
                        div()
                            .id(SharedString::from(format!(
                                "glass-composer-option-group-{}-{index}",
                                chip.id
                            )))
                            .debug_selector({
                                let id = chip.id.clone();
                                let group = group.clone();
                                move || format!("composer-option-group:{id}:{group}")
                            })
                            .w_full()
                            .when(!is_first_group, |this| {
                                this.pt(px(6.))
                                    .mt(px(4.))
                                    .border_t_1()
                                    .border_color(if dark {
                                        rgba(theme.glass_line())
                                    } else {
                                        rgb(p.border)
                                    })
                            })
                            .px(px(8.))
                            .pt(px(if is_first_group { 2. } else { 0. }))
                            .pb(px(3.))
                            .text_size(px(10.5))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text_muted))
                            .child(group.clone())
                            .into_any_element(),
                    );
                }
            } else {
                current_group = None;
            }

            let is_selected = selection.as_ref() == Some(&option.value);
            let hover_bg = if is_selected {
                rgb(theme.tokens().accent_tint_hover)
            } else if dark {
                rgba(0xffffff10)
            } else {
                rgb(p.surface_subtle)
            };
            rows.push(
                div()
                    .id(SharedString::from(format!(
                        "glass-composer-option-{}-{index}",
                        chip.id
                    )))
                    .debug_selector({
                        let id = chip.id.clone();
                        let value = option.value.clone();
                        move || format!("composer-option:{id}:{value}")
                    })
                    .h(px(28.))
                    .flex_shrink_0()
                    .w_full()
                    .min_w_0()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.5))
                    .when(is_selected, |el| {
                        el.bg(rgb(p.accent_tint))
                            .font_weight(gpui::FontWeight::MEDIUM)
                    })
                    .text_color(rgb(if is_selected { p.accent } else { p.text }))
                    .cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
                    .on_click({
                        let chip_id = chip.id.clone();
                        let value = option.value.clone();
                        cx.listener(move |this, _, _, cx| {
                            this.chip_values.insert(chip_id.clone(), value.clone());
                            this.open_chip = None;
                            this.chip_menu_category = None;
                            cx.emit(ComposerEvent::ChipSelected {
                                chip: chip_id.clone(),
                                value: value.clone(),
                            });
                            cx.notify();
                        })
                    })
                    .when(!chip.option_avatars.is_empty(), |row| {
                        let leading = if let Some(avatar) = chip.option_avatars.get(&option.value) {
                            avatar.clone().size(18.).theme(theme).into_any_element()
                        } else {
                            div()
                                .size(px(18.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .when_some(chip.icon, |slot, icon| slot.child(icon.render(14.)))
                                .into_any_element()
                        };
                        row.child(leading)
                    })
                    .child(
                        div()
                            .id(("composer-option-label", index))
                            .debug_selector(move || format!("composer-option-label-{index}").into())
                            .flex_1()
                            .min_w_0()
                            .text_ellipsis()
                            .child(option.label.clone()),
                    )
                    .when_some(option.badge.clone(), |row, badge| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(if is_selected {
                                    rgb(p.accent).opacity(0.14)
                                } else {
                                    rgb(p.surface_subtle)
                                })
                                .text_size(px(10.))
                                .text_color(rgb(if is_selected { p.accent } else { p.text_muted }))
                                .child(badge),
                        )
                    })
                    .child(
                        div()
                            .id(("composer-option-check", index))
                            .debug_selector(move || format!("composer-option-check-{index}").into())
                            .w(px(14.))
                            .flex_shrink_0()
                            .text_size(px(12.))
                            .text_color(rgb(p.accent))
                            .child(if is_selected { "✓" } else { "" }),
                    )
                    .into_any_element(),
            );
        }

        let category_bar = show_category_tabs.then(|| {
            let tab_btn = |id_suffix: String,
                           label: SharedString,
                           target: Option<SharedString>,
                           selected: bool| {
                div()
                    .id(SharedString::from(format!(
                        "composer-chip-cat-{}-{id_suffix}",
                        chip.id
                    )))
                    .flex_1()
                    .h(px(24.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(11.))
                    .when(selected, |el| {
                        el.bg(if dark {
                            rgba(0xffffff16)
                        } else {
                            rgb(p.surface)
                        })
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(p.text))
                    })
                    .when(!selected, |el| {
                        el.text_color(rgb(p.text_muted))
                            .hover(|s| s.text_color(rgb(p.text)))
                    })
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chip_menu_category = target.clone();
                        cx.notify();
                    }))
            };
            let mut bar = div()
                .w_full()
                .flex_shrink_0()
                .p(px(2.))
                .mb(px(4.))
                .rounded(px(8.))
                .bg(if dark {
                    rgba(0xffffff0a)
                } else {
                    rgb(p.surface_subtle)
                })
                .flex()
                .items_center()
                .gap(px(2.))
                .child(tab_btn(
                    "all".into(),
                    "全部".into(),
                    None,
                    active_category.is_none(),
                ));
            for (idx, cat) in categories.iter().enumerate() {
                bar = bar.child(tab_btn(
                    idx.to_string(),
                    cat.clone(),
                    Some(cat.clone()),
                    active_category.as_ref() == Some(cat),
                ));
            }
            bar
        });

        deferred(
            crate::components::ThemeSurfaceExt::glass_overlay(
                div()
                    .absolute()
                    .bottom(px(32.))
                    .right_0()
                    .id("glass-composer-chip-menu")
                    .debug_selector(|| "composer-chip-menu".into())
                    .w(px(menu_width))
                    .p(px(6.))
                    .flex()
                    .flex_col(),
                theme,
                crate::components::OverlaySurface::Menu,
                crate::desktop::reduce_transparency(cx),
            )
            .shadow_lg()
                .occlude()
                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                    if this.open_chip.take().is_some() {
                        this.chip_menu_category = None;
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_scroll_wheel(|_, _, cx| cx.stop_propagation())
                .children(category_bar)
                .child(
                    div()
                        .id("glass-composer-chip-menu-list")
                        .w_full()
                        .max_h(px(300.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap(px(1.))
                        .children(rows),
                ),
        )
        .with_priority(20)
        .into_any_element()
    }

    /// Thumbnail strip of pasted images above the input; each thumb can be
    /// removed before submitting.
    pub(super) fn attachments_element(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let dark = theme.is_dark();
        let thumbs = self.attachments.iter().enumerate().map(|(index, image)| {
            div()
                .id(SharedString::from(format!(
                    "glass-composer-attachment-{index}"
                )))
                .relative()
                .size(px(48.))
                .flex_shrink_0()
                .rounded(px(8.))
                .border_1()
                .border_color(if dark {
                    rgba(theme.glass_line())
                } else {
                    rgb(p.border)
                })
                .overflow_hidden()
                .child(
                    img(image.thumbnail_source())
                        .size(px(48.))
                        .object_fit(ObjectFit::Cover),
                )
                .child(
                    div()
                        .id(SharedString::from(format!(
                            "glass-composer-attachment-remove-{index}"
                        )))
                        .absolute()
                        .top(px(2.))
                        .right(px(2.))
                        .size(px(16.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(5.))
                        .bg(rgba(0x000000aa))
                        .text_color(rgb(0xffffff))
                        .cursor_pointer()
                        .hover(move |style| style.bg(rgb(p.accent)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if index < this.attachments.len() {
                                this.attachments.remove(index).remove_thumbnail(cx);
                                cx.emit(ComposerEvent::AttachmentsChanged);
                                cx.notify();
                            }
                        }))
                        .child(Icon::Close.render(10.)),
                )
        });
        div()
            .id("glass-composer-attachments")
            .w_full()
            .min_w_0()
            .px(px(13.))
            .pt(px(10.))
            .flex()
            .gap(px(8.))
            .overflow_x_scroll()
            .children(thumbs)
            .into_any_element()
    }

    pub(super) fn matching_context_entries(&self, cx: &App) -> Vec<(ComposerContextEntry, usize)> {
        let query = self.context_filter(cx).replace('\\', "/");
        let mut rows = Vec::new();
        let mut child = 1; // Panel title.
        for section in &self.context_sections {
            let entries: Vec<_> = section
                .entries
                .iter()
                .filter(|entry| Self::context_entry_matches(entry, &query))
                .collect();
            if entries.is_empty() {
                continue;
            }
            child += usize::from(section.title.is_some());
            for entry in entries {
                rows.push((entry.clone(), child));
                child += 1;
            }
        }
        rows
    }

    pub(super) fn context_entry_matches(entry: &ComposerContextEntry, query: &str) -> bool {
        query.is_empty()
            || entry
                .label
                .to_lowercase()
                .replace('\\', "/")
                .contains(query)
            || entry
                .description
                .as_ref()
                .is_some_and(|text| text.to_lowercase().replace('\\', "/").contains(query))
    }

    pub(super) fn move_context_selection(&mut self, up: bool, cx: &mut Context<Self>) {
        let entries = self.matching_context_entries(cx);
        if entries.is_empty() {
            return;
        }
        let current = self.context_selected.min(entries.len() - 1);
        self.context_selected = if up {
            (current + entries.len() - 1) % entries.len()
        } else {
            (current + 1) % entries.len()
        };
        self.context_scroll
            .scroll_to_item(entries[self.context_selected].1);
        cx.notify();
    }

    pub(super) fn select_context_entry(
        &mut self,
        entry: ComposerContextEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_context_panel(cx);
        window.focus(&self.editor.focus_handle(cx), cx);
        if entry.insert_mention {
            self.add_mention(
                entry.label.clone(),
                entry.color.unwrap_or(crate::theme::resolve_theme(self.theme, cx).palette().accent),
                cx,
            );
        }
        cx.emit(ComposerEvent::ContextSelected {
            id: entry.id,
            label: entry.label,
        });
        cx.notify();
    }

    pub(super) fn accept_context_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.matching_context_entries(cx);
        if !entries.is_empty() {
            let entry = entries[self.context_selected.min(entries.len() - 1)]
                .0
                .clone();
            self.select_context_entry(entry, window, cx);
        }
    }

    /// Builds the context panel (添加 / at-mention panel) anchored above the card.
    pub(super) fn context_panel_element(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let dark = theme.is_dark();
        let glass_blur = theme.uses_glass_blur() && !crate::desktop::reduce_transparency(cx);
        let (surface_bg, surface_border) = if glass_blur {
            (rgba(theme.menu_material()), rgba(theme.glass_line()))
        } else {
            (rgb(p.surface), rgb(p.border))
        };
        let hover_bg = if dark {
            rgba(0xffffff12)
        } else {
            rgba(0x0000000a)
        };
        let selected_bg = if dark {
            rgba(0x2d7df633)
        } else {
            rgba(0x3b82f61c)
        };
        let selected_border = if dark {
            rgba(0x2d7df666)
        } else {
            rgba(0x3b82f640)
        };

        let query = self
            .context_query(cx)
            .map(|(_, query)| query)
            .unwrap_or_default();
        let match_query = query.replace('\\', "/");
        let mut matches = 0;
        let selected_index = self
            .context_selected
            .min(self.matching_context_entries(cx).len().saturating_sub(1));

        let mut list = div()
            .id("glass-composer-context-panel-scroll")
            .track_scroll(&self.context_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(6.))
            .flex()
            .flex_col()
            .gap(px(2.));

        let mut rendered_sections = 0usize;
        for section in &self.context_sections {
            let entries: Vec<_> = section
                .entries
                .iter()
                .filter(|entry| Self::context_entry_matches(entry, &match_query))
                .collect();
            if entries.is_empty() {
                continue;
            }
            if rendered_sections > 0 {
                list = list.child(
                    div()
                        .my(px(4.))
                        .mx(px(8.))
                        .h(px(1.))
                        .flex_shrink_0()
                        .bg(rgb(p.border).opacity(0.6)),
                );
            }
            rendered_sections += 1;
            let start_index = matches;
            matches += entries.len();
            if let Some(title) = &section.title {
                list = list.child(
                    div()
                        .px(px(8.))
                        .pt(px(4.))
                        .pb(px(3.))
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(p.text_muted))
                        .child(title.clone()),
                );
            }
            for (index, entry) in entries.into_iter().enumerate() {
                let selected = start_index + index == selected_index;
                let entry_color = entry
                    .color
                    .map(|c| theme.tokens().resolve(c))
                    .unwrap_or(p.accent);
                let description = entry
                    .description
                    .as_ref()
                    .filter(|desc| desc.as_ref() != entry.label.as_ref())
                    .cloned();
                list = list.child(
                    div()
                        .id(SharedString::from(format!(
                            "glass-composer-context-{}",
                            entry.id
                        )))
                        .debug_selector({
                            let id = entry.id.clone();
                            move || format!("composer-context:{id}")
                        })
                        .h(px(34.))
                        .flex_shrink_0()
                        .px(px(8.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if selected {
                            selected_border
                        } else {
                            rgba(0x00000000)
                        })
                        .cursor_pointer()
                        .when(selected, |row| row.bg(selected_bg))
                        .when(!selected, |row| row.hover(move |style| style.bg(hover_bg)))
                        .on_click({
                            let entry = entry.clone();
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.select_context_entry(entry.clone(), window, cx);
                            })
                        })
                        .when_some(entry.icon, |row, icon| {
                            row.child(
                                div()
                                    .w(px(22.))
                                    .h(px(22.))
                                    .flex_shrink_0()
                                    .rounded(px(6.))
                                    .bg(rgb(entry_color).opacity(0.12))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(entry_color))
                                    .child(icon.render(13.)),
                            )
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(13.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(if selected { p.accent } else { p.text }))
                                .child(entry.label.clone()),
                        )
                        .when_some(description, |row, description| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text_muted))
                                    .child(description),
                            )
                        }),
                );
            }
        }

        if matches == 0 {
            list = list.child(
                div()
                    .p_4()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .text_color(rgb(p.text_muted))
                    .debug_selector(|| "composer-context-empty".into())
                    .child(format!("没有匹配“{query}”的上下文")),
            );
        }

        let panel = crate::components::ThemeSurfaceExt::glass_overlay(
            div()
                .id("glass-composer-context-panel")
                .absolute()
                .left_0()
                .right_0()
                .bottom(relative(1.))
                .mb(px(8.))
                .max_h(px(420.))
                .flex()
                .flex_col()
                .overflow_hidden(),
            theme,
            crate::components::OverlaySurface::Menu,
            crate::desktop::reduce_transparency(cx),
        )
        .rounded(px(14.))
        .border_color(surface_border)
        .bg(surface_bg)
        .shadow_xl()
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_context_panel(cx);
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .px(px(14.))
                    .py(px(10.))
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(p.border).opacity(0.6))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(p.text))
                            .child(self.context_title.clone()),
                    )
                    .when(!query.is_empty(), |header| {
                        header.child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(5.))
                                .bg(rgb(p.accent_tint))
                                .text_size(px(11.))
                                .text_color(rgb(p.accent))
                                .child(format!("@{query}")),
                        )
                    }),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(list)
                    .child(
                        crate::components::ScrollFade::new(if dark { p.panel } else { p.surface })
                            .from_scroll(&self.context_scroll)
                            .height(14.)
                            .render(),
                    ),
            )
            .when(!self.context_hints.is_empty(), |panel| {
                panel.child(
                    div()
                        .px(px(12.))
                        .py(px(8.))
                        .flex_shrink_0()
                        .border_t_1()
                        .border_color(rgb(p.border).opacity(0.6))
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .children(self.context_hints.iter().map(|(key, label)| {
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .child(
                                    div()
                                        .h(px(20.))
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .rounded(px(5.))
                                        .border_1()
                                        .border_color(surface_border)
                                        .text_size(px(11.))
                                        .text_color(rgb(p.text_muted))
                                        .child(key.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.text_muted))
                                        .child(label.clone()),
                                )
                        })),
                )
            });

        deferred(panel).with_priority(20).into_any_element()
    }
}

pub(super) fn icon_action(
    id: SharedString,
    icon: Icon,
    p: crate::theme::ThemePalette,
    dark: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size(px(26.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .text_color(rgb(p.text_muted))
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(if dark {
                    rgba(0xffffff14)
                } else {
                    rgb(p.surface_subtle)
                })
                .text_color(rgb(p.text))
        })
        .child(icon.render(14.))
}

pub(super) fn parse_btw_prefix(text: &str) -> Option<&str> {
    let trimmed = text.trim_start();
    let rest = trimmed
        .strip_prefix("/btw")
        .or_else(|| trimmed.strip_prefix("/BTW"))?;
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !first.is_whitespace() {
        return None;
    }
    let question = rest.trim();
    (!question.is_empty()).then_some(question)
}

