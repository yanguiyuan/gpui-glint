use super::*;

#[derive(Clone, Default)]
pub(super) struct ShellTasksSlot(std::rc::Rc<std::cell::RefCell<Option<Entity<background_tasks::Tasks>>>>);

impl ShellTasksSlot {
    pub(super) fn set(&self, tasks: Entity<background_tasks::Tasks>) {
        *self.0.borrow_mut() = Some(tasks);
    }

    pub(super) fn get(&self) -> Option<Entity<background_tasks::Tasks>> {
        self.0.borrow().clone()
    }
}

#[derive(Clone, Default)]
pub(super) struct ShellRouteSlot(std::rc::Rc<std::cell::RefCell<Option<Entity<RouteIndicator>>>>);

impl ShellRouteSlot {
    pub(super) fn set(&self, indicator: Entity<RouteIndicator>) {
        *self.0.borrow_mut() = Some(indicator);
    }

    pub(super) fn get(&self) -> Option<Entity<RouteIndicator>> {
        self.0.borrow().clone()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IndicatorEvent {
    Back,
    Forward,
    ToggleSplit,
}

pub(super) struct RouteIndicator {
    theme: ThemePreset,
    can_back: bool,
    can_forward: bool,
    split_active: bool,
}

impl EventEmitter<IndicatorEvent> for RouteIndicator {}

impl RouteIndicator {
    pub(super) fn new(theme: ThemePreset) -> Self {
        Self {
            theme,
            can_back: false,
            can_forward: false,
            split_active: false,
        }
    }

    pub(super) fn set_state(
        &mut self,
        theme: ThemePreset,
        can_back: bool,
        can_forward: bool,
        split_active: bool,
        cx: &mut Context<Self>,
    ) {
        if self.theme != theme
            || self.can_back != can_back
            || self.can_forward != can_forward
            || self.split_active != split_active
        {
            self.theme = theme;
            self.can_back = can_back;
            self.can_forward = can_forward;
            self.split_active = split_active;
            cx.notify();
        }
    }
}

impl Render for RouteIndicator {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.theme.palette();
        let can_back = self.can_back;
        let can_forward = self.can_forward;
        let split_active = self.split_active;
        let nav_btn = |id: &'static str, icon: Icon, enabled: bool| {
            let disabled_color = gpui::rgba((p.text_muted << 8) | 0x48);
            div()
                .id(id)
                .w(px(20.))
                .h(px(20.))
                .rounded(px(5.))
                .flex()
                .items_center()
                .justify_center()
                .when(enabled, |b| {
                    b.text_color(rgb(p.text_muted))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                })
                .when(!enabled, |b| b.text_color(disabled_color))
                .child(icon.render(11.))
        };
        div()
            .flex()
            .items_center()
            .gap(px(4.))
            .flex_shrink_0()
            .child(
                nav_btn("wb-nav-back", Icon::ArrowLeft, can_back).when(can_back, |b| {
                    b.on_click(cx.listener(|_, _, _, cx| cx.emit(IndicatorEvent::Back)))
                }),
            )
            .child(
                nav_btn("wb-nav-forward", Icon::ArrowRight, can_forward).when(can_forward, |b| {
                    b.on_click(cx.listener(|_, _, _, cx| cx.emit(IndicatorEvent::Forward)))
                }),
            )
            .child(
                div()
                    .id("wb-toggle-split")
                    .h(px(22.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .cursor_pointer()
                    .text_size(px(10.5))
                    .when(split_active, |b| {
                        b.bg(rgb(p.accent_tint))
                            .border_1()
                            .border_color(rgb(p.accent))
                            .text_color(rgb(p.accent))
                    })
                    .when(!split_active, |b| {
                        b.text_color(rgb(p.text_muted))
                            .hover(|s| s.bg(rgb(p.surface_subtle)).text_color(rgb(p.text)))
                    })
                    .child(Icon::Sidebar.render(11.))
                    .child("分屏")
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(IndicatorEvent::ToggleSplit);
                    })),
            )
    }
}

pub(super) fn build_module_shell(
    module: ModuleKind,
    shell_modes: popout::ShellModeMap,
    rail: Entity<Navigation>,
    route_slot: ShellRouteSlot,
    task_slot: ShellTasksSlot,
    workbench_weak: gpui::WeakEntity<Workbench>,
) -> ShellRenderer {
    std::rc::Rc::new(move |mut slots| {
        let mode = popout::get_shell_mode(&shell_modes, module);
        let transition_key = format!("wb-{}-{module:?}", mode.surface_key());
        match mode {
        ShellMode::FullMain => {
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap_3()
                .text_size(px(12.))
                .child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .pl(px(if cfg!(target_os = "macos") { 80. } else { 16. }))
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .items_center()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .window_control_area(gpui::WindowControlArea::Drag)
                                .when(!cfg!(target_os = "windows"), |region| {
                                    region.on_mouse_down(
                                        MouseButton::Left,
                                        |event, window, _| {
                                            if event.click_count == 2 {
                                                window.zoom_window();
                                            } else {
                                                window.start_window_move();
                                            }
                                        },
                                    )
                                })
                                .child("Glint Workbench"),
                        )
                        .when_some(route_slot.get(), |header, indicator| {
                            header.child(indicator)
                        }),
                )
                .child(div().flex_1().min_w_0().h_full().child(slots.topbar))
                .when_some(task_slot.get(), |bar, tasks| {
                    bar.child(div().flex_shrink_0().pr_3().child(tasks))
                })
                .into_any_element();
            AppLayout::from_slots(slots)
                .transition_key(transition_key)
                .navigation_rail(rail.clone())
                .navigation_rail_width(46.)
                .into_any_element()
        }
        ShellMode::SplitPrimary(_route) => {
            let theme = slots.theme;
            let weak_pop = workbench_weak.clone();
            let pop_btn = IconButton::new(Icon::External, "在独立窗口打开")
                .plain()
                .theme(theme)
                .render()
                .id(gpui::ElementId::Name(
                    format!("split-pri-popout-{module:?}").into(),
                ))
                .w(px(22.))
                .h(px(22.))
                .flex_shrink_0()
                .on_click(move |_, window, cx| {
                    let _ = weak_pop.update(cx, |wb, cx| {
                        let route = wb.route;
                        wb.popout_route(route, window, cx);
                    });
                });
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(6.))
                .pr(px(4.))
                .text_size(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .child(slots.topbar),
                )
                .child(pop_btn)
                .into_any_element();
            AppLayout::from_slots(slots)
                .embedded(true)
                .outer_margins(false, false)
                .topbar_height(36.)
                .transition_key(transition_key)
                .window_controls(false)
                .into_any_element()
        }
        ShellMode::SplitSecondary(route) => {
            let p = slots.theme.palette();
            let theme = slots.theme;
            let weak_pick = workbench_weak.clone();
            let weak_swap = workbench_weak.clone();
            let weak_pop = workbench_weak.clone();
            let weak_close = workbench_weak.clone();
            let route_title = navigation::entry_for_route(route).title;
            let picker_badge = div()
                .id(gpui::ElementId::Name(
                    format!("split-sec-picker-{module:?}").into(),
                ))
                .h(px(22.))
                .px(px(6.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .gap(px(4.))
                .flex_shrink_0()
                .bg(rgb(p.surface_subtle))
                .border_1()
                .border_color(rgb(p.border))
                .text_size(px(11.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .hover(|s| s.border_color(rgb(p.accent)))
                .child(div().font_weight(gpui::FontWeight::MEDIUM).child(route_title))
                .child(Icon::ChevronDown.render(10.).text_color(rgb(p.text_muted)))
                .on_mouse_down(MouseButton::Left, move |event, _, cx| {
                    cx.stop_propagation();
                    let pos = event.position;
                    let _ = weak_pick.update(cx, |wb, cx| {
                        wb.open_secondary_picker(pos, cx);
                    });
                });
            let actions = div()
                .flex()
                .items_center()
                .gap(px(2.))
                .flex_shrink_0()
                .child(
                    IconButton::new(Icon::Shuffle, "换到左侧主屏")
                        .plain()
                        .theme(theme)
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("split-sec-swap-{module:?}").into(),
                        ))
                        .w(px(22.))
                        .h(px(22.))
                        .on_click(move |_, window, cx| {
                            let _ = weak_swap.update(cx, |wb, cx| {
                                wb.swap_split_panes(window, cx);
                            });
                        }),
                )
                .child(
                    IconButton::new(Icon::External, "在独立窗口打开")
                        .plain()
                        .theme(theme)
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("split-sec-popout-{module:?}").into(),
                        ))
                        .w(px(22.))
                        .h(px(22.))
                        .on_click(move |_, window, cx| {
                            let _ = weak_pop.update(cx, |wb, cx| {
                                if let Some(sec) = wb.secondary_route {
                                    wb.popout_route(sec, window, cx);
                                }
                            });
                        }),
                )
                .child(
                    IconButton::new(Icon::Close, "关闭副屏")
                        .plain()
                        .theme(theme)
                        .render()
                        .id(gpui::ElementId::Name(
                            format!("split-sec-close-{module:?}").into(),
                        ))
                        .w(px(22.))
                        .h(px(22.))
                        .on_click(move |_, window, cx| {
                            let _ = weak_close.update(cx, |wb, cx| {
                                wb.close_split(window, cx);
                            });
                        }),
                );
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(4.))
                .pr(px(8.))
                .text_size(px(12.))
                .child(picker_badge)
                .child(div().w(px(1.)).h(px(14.)).flex_shrink_0().bg(rgb(p.border)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .child(slots.topbar),
                )
                .child(actions)
                .into_any_element();
            AppLayout::from_slots(slots)
                .embedded(true)
                .outer_margins(false, true)
                .topbar_height(36.)
                .transition_key(transition_key)
                .window_controls(false)
                .into_any_element()
        }
        ShellMode::PopoutWindow => {
            let p = slots.theme.palette();
            let theme = slots.theme;
            let weak_recall = workbench_weak.clone();
            let recall_btn = Button::new("收回主窗口")
                .kind(ButtonKind::Glass)
                .size(ButtonSize::Mini)
                .theme(theme)
                .render()
                .id("popout-recall-btn")
                .on_click(move |_, _, cx| {
                    let _ = weak_recall.update(cx, |wb, cx| {
                        wb.recall_popout(module, None, cx);
                    });
                });
            let divider = || {
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .flex_shrink_0()
                    .bg(rgb(p.border))
            };
            slots.topbar = div()
                .size_full()
                .flex()
                .items_center()
                .gap_2p5()
                .text_size(px(12.))
                .child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_shrink_0()
                        .pl(px(if cfg!(target_os = "macos") { 84. } else { 14. }))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .window_control_area(gpui::WindowControlArea::Drag)
                        .when(!cfg!(target_os = "windows"), |region| {
                            region.on_mouse_down(MouseButton::Left, |event, window, _| {
                                if event.click_count == 2 {
                                    window.zoom_window();
                                } else {
                                    window.start_window_move();
                                }
                            })
                        })
                        .child(format!("Glint · {}", module.label())),
                )
                .child(divider())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .child(slots.topbar),
                )
                .child(divider())
                .child(div().flex_shrink_0().pr(px(12.)).child(recall_btn))
                .into_any_element();
            AppLayout::from_slots(slots)
                .transition_key(transition_key)
                .into_any_element()
        }
        }
    })
}
