use super::*;

impl Workbench {
    pub(super) fn make_module_shell(&self, module: ModuleKind, cx: &mut Context<Self>) -> ShellRenderer {
        let route_slot = ShellRouteSlot::default();
        route_slot.set(self.route_indicator.clone());
        build_module_shell(
            module,
            self.shell_modes.clone(),
            self.navigation.clone(),
            route_slot,
            self.task_menu_slot.clone(),
            cx.entity().downgrade(),
        )
    }

    pub(super) fn sync_shell_modes(&self, cx: &mut Context<Self>) {
        let is_split = self.secondary_route.is_some();
        let sec_route = self.secondary_route.unwrap_or(self.route);
        for kind in ModuleKind::ALL {
            let mode = if self.popouts.contains_key(&kind) {
                ShellMode::PopoutWindow
            } else if is_split {
                if self.route.module() == kind {
                    ShellMode::SplitPrimary(self.route)
                } else {
                    ShellMode::SplitSecondary(sec_route)
                }
            } else {
                ShellMode::FullMain
            };
            popout::set_shell_mode(&self.shell_modes, kind, mode);
        }
        self.agent.update(cx, |agent, cx| {
            agent.set_host_split_pane(is_split, cx);
        });
        if let Some(db) = &self.db {
            db.update(cx, |db, cx| db.set_host_split_pane(is_split, cx));
        }
    }

    pub(super) fn is_route_visible_in_main(&self, route: Route) -> bool {
        self.route.module() == route.module()
            || self
                .secondary_route
                .is_some_and(|sec| sec.module() == route.module())
    }

    pub(super) fn persist_layout_state(&mut self) {
        self.persisted_state.last_route = Some(state::route_to_id(self.route).to_owned());
        self.persisted_state.secondary_route = self
            .secondary_route
            .map(|r| state::route_to_id(r).to_owned());
        self.persisted_state.split_ratio = Some(self.split_ratio);
        state::save(&self.persisted_state);
    }

    pub(crate) fn set_route_and_persist(
        &mut self,
        route: Route,
        record_history: bool,
        cx: &mut Context<Self>,
    ) {
        if self.route != route {
            if record_history {
                self.route_back.push(self.route);
                if self.route_back.len() > 40 {
                    self.route_back.remove(0);
                }
                self.route_forward.clear();
            }
            self.route = route;
            self.sync_shell_modes(cx);
            self.persist_layout_state();
            let _ = cx;
        }
    }

    pub(crate) fn toggle_nav_visibility(&mut self, id: &str, cx: &mut Context<Self>) {
        if !navigation::is_toggleable_nav_id(id) {
            return;
        }
        if !self.hidden_nav_ids.remove(id) {
            self.hidden_nav_ids.insert(id.to_owned());
        }
        self.persist_hidden_nav_ids();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn reset_rail_visibility(&mut self, cx: &mut Context<Self>) {
        if self.hidden_nav_ids.is_empty() {
            return;
        }
        self.hidden_nav_ids.clear();
        self.persist_hidden_nav_ids();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(super) fn persist_hidden_nav_ids(&mut self) {
        let mut ids: Vec<String> = self.hidden_nav_ids.iter().cloned().collect();
        ids.sort();
        self.persisted_state.hidden_nav_ids = ids;
        state::save(&self.persisted_state);
    }

    pub(crate) fn set_customizer_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.customizer_open != open {
            self.customizer_open = open;
            self.sync_web_occlusion(cx);
            self.sync_navigation(cx);
            cx.notify();
        }
    }

    pub(crate) fn close_rail_menu(&mut self, cx: &mut Context<Self>) {
        if self.rail_menu.take().is_some() {
            self.sync_web_occlusion(cx);
            cx.notify();
        }
    }

    pub(crate) fn open_secondary_picker(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.rail_menu = None;
        self.customizer_open = false;
        self.secondary_picker = Some(position);
        self.sync_web_occlusion(cx);
        cx.notify();
    }

    pub(crate) fn close_secondary_picker(&mut self, cx: &mut Context<Self>) {
        if self.secondary_picker.take().is_some() {
            self.sync_web_occlusion(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_tasks_menu_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.tasks_menu_open != open {
            self.tasks_menu_open = open;
            self.sync_web_occlusion(cx);
        }
    }

    pub(super) fn sync_web_occlusion(&self, cx: &mut Context<Self>) {
        let occluded = self.tasks_menu_open
            || self.customizer_open
            || self.rail_menu.is_some()
            || self.secondary_picker.is_some()
            || self.switcher.read(cx).is_open();
        if let Some(web) = &self.web {
            web.update(cx, |web, cx| web.set_host_occluded(occluded, cx));
        }
    }

    pub(crate) fn deactivate_leaving_route(
        &self,
        next: Route,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let secondary_is_web = self
            .secondary_route
            .is_some_and(|sec| matches!(sec, Route::Web));
        let secondary_is_api = self
            .secondary_route
            .is_some_and(|sec| matches!(sec, Route::Api(_)));
        let secondary_is_settings = self
            .secondary_route
            .is_some_and(|sec| matches!(sec, Route::Settings));
        let web_popped = self.popouts.contains_key(&ModuleKind::Web);
        let api_popped = self.popouts.contains_key(&ModuleKind::Api);
        let settings_popped = self.popouts.contains_key(&ModuleKind::Settings);

        if matches!(self.route, Route::Web)
            && !matches!(next, Route::Web)
            && !secondary_is_web
            && !web_popped
            && let Some(web) = &self.web
        {
            web.update(cx, |web, cx| web.deactivate(window, cx));
        }
        if matches!(self.route, Route::Api(_))
            && !matches!(next, Route::Api(_))
            && !secondary_is_api
            && !api_popped
        {
            self.api.update(cx, |api, cx| api.deactivate(window, cx));
        }
        if matches!(self.route, Route::Settings)
            && !matches!(next, Route::Settings)
            && !secondary_is_settings
            && !settings_popped
            && let Some(settings) = &self.settings
        {
            settings.update(cx, |settings, cx| settings.deactivate(cx));
        }
    }

    pub(super) fn activate_route_entity(&mut self, target: Route, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            Route::Api(page) => {
                self.api
                    .update(cx, |api, cx| api.navigate(page, window, cx));
            }
            Route::Agent(page) => {
                self.agent
                    .update(cx, |agent, cx| agent.navigate(page, window, cx));
            }
            Route::Db => {
                self.ensure_db(cx);
            }
            Route::Markdown => {
                let focus = self.ensure_markdown(cx).read(cx).focus.clone();
                window.focus(&focus, cx);
            }
            Route::Requirements => {
                self.ensure_req(cx);
            }
            Route::Review => {
                let review = self.ensure_review(cx);
                review.update(cx, |review, cx| {
                    review.reload_ai_config(cx);
                    review.sync_active_project(cx);
                });
            }
            Route::Apps => {
                self.ensure_apps(cx);
            }
            Route::Plugins => {
                self.ensure_plugins(cx).update(cx, |page, cx| page.open(cx));
            }
            Route::Web => {
                let web = self.ensure_web(cx);
                web.update(cx, |web, cx| web.activate(window, cx));
            }
            Route::Settings => {
                let settings = self.ensure_settings(cx);
                self.sync_review_model_options(cx);
                settings.update(cx, |settings, cx| settings.activate(window, cx));
            }
        }
    }

    pub(crate) fn open_in_split(&mut self, target: Route, window: &mut Window, cx: &mut Context<Self>) {
        // Chat + Projects share the single AgentWorkspace entity: route to built-in side-by-side mode!
        if matches!(
            (self.route, target),
            (
                Route::Agent(glint_agent::Page::Chat),
                Route::Agent(glint_agent::Page::Projects)
            ) | (
                Route::Agent(glint_agent::Page::Projects),
                Route::Agent(glint_agent::Page::Chat)
            )
        ) {
            if self.secondary_route.is_some() {
                self.close_split(window, cx);
            }
            self.dispatch(
                Action::Navigate(Route::Agent(glint_agent::Page::Projects)),
                window,
                cx,
            );
            self.agent.update(cx, |agent, cx| {
                agent.set_project_agent_open(true, Some(window), cx);
            });
            return;
        }
        // Prevent mounting the exact same module entity in both panes.
        if target.module() == self.route.module() {
            self.dispatch(Action::Navigate(target), window, cx);
            return;
        }
        if self.popouts.contains_key(&target.module()) {
            self.recall_popout(target.module(), Some(window), cx);
        }
        self.activate_route_entity(target, window, cx);
        let old_secondary = self.secondary_route;
        self.secondary_route = Some(target);
        if let Some(old) = old_secondary
            && old.module() != target.module()
            && !self.is_route_visible_in_main(old)
            && !self.popouts.contains_key(&old.module())
        {
            match old {
                Route::Web => {
                    if let Some(web) = &self.web {
                        web.update(cx, |web, cx| web.deactivate(window, cx));
                    }
                }
                Route::Api(_) => {
                    self.api.update(cx, |api, cx| api.deactivate(window, cx));
                }
                _ => {}
            }
        }
        self.sync_shell_modes(cx);
        self.persist_layout_state();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn close_split(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(closed) = self.secondary_route.take() else {
            return;
        };
        if !self.is_route_visible_in_main(closed) && !self.popouts.contains_key(&closed.module()) {
            match closed {
                Route::Web => {
                    if let Some(web) = &self.web {
                        web.update(cx, |web, cx| web.deactivate(window, cx));
                    }
                }
                Route::Api(_) => {
                    self.api.update(cx, |api, cx| api.deactivate(window, cx));
                }
                _ => {}
            }
        }
        self.sync_shell_modes(cx);
        self.persist_layout_state();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.secondary_route.is_some() {
            self.close_split(window, cx);
            return;
        }
        if self.route == Route::Agent(glint_agent::Page::Projects)
            && self.agent.read(cx).project_agent_open()
        {
            self.agent.update(cx, |agent, cx| {
                agent.set_project_agent_open(false, Some(window), cx);
            });
            return;
        }
        if self.route == Route::Agent(glint_agent::Page::Chat) {
            self.open_in_split(Route::Agent(glint_agent::Page::Projects), window, cx);
            return;
        }
        let target = self
            .route_back
            .iter()
            .rev()
            .copied()
            .find(|r| r.module() != self.route.module())
            .unwrap_or(match self.route.module() {
                ModuleKind::Agent => Route::Db,
                ModuleKind::Db | ModuleKind::Api => Route::Agent(glint_agent::Page::Projects),
                _ => Route::Agent(glint_agent::Page::Chat),
            });
        self.open_in_split(target, window, cx);
    }

    pub(crate) fn swap_split_panes(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sec) = self.secondary_route.replace(self.route) {
            self.route = sec;
            self.sync_shell_modes(cx);
            self.persist_layout_state();
            self.sync_navigation(cx);
            cx.notify();
        }
    }

    pub(crate) fn navigate_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prev) = self.route_back.pop() else {
            return;
        };
        let current = self.route;
        self.route_forward.push(current);
        self.apply_navigation_without_history(prev, window, cx);
    }

    pub(crate) fn navigate_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.route_forward.pop() else {
            return;
        };
        let current = self.route;
        self.route_back.push(current);
        self.apply_navigation_without_history(next, window, cx);
    }

    pub(super) fn apply_navigation_without_history(
        &mut self,
        next: Route,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .secondary_route
            .is_some_and(|sec| sec.module() == next.module())
        {
            self.secondary_route = Some(self.route);
        } else {
            self.deactivate_leaving_route(next, window, cx);
        }
        self.activate_route_entity(next, window, cx);
        self.set_route_and_persist(next, false, cx);
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(super) fn module_view(&mut self, module: ModuleKind, cx: &mut Context<Self>) -> AnyView {
        match module {
            ModuleKind::Agent => self.agent.clone().into(),
            ModuleKind::Api => self.api.clone().into(),
            ModuleKind::Db => self.ensure_db(cx).into(),
            ModuleKind::Markdown => self.ensure_markdown(cx).into(),
            ModuleKind::Requirements => self.ensure_req(cx).into(),
            ModuleKind::Review => self.ensure_review(cx).into(),
            ModuleKind::Web => self.ensure_web(cx).into(),
            ModuleKind::Apps => self.ensure_apps(cx).into(),
            ModuleKind::Plugins => self.ensure_plugins(cx).into(),
            ModuleKind::Settings => self.ensure_settings(cx).into(),
        }
    }

    pub(crate) fn popout_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let module = route.module();
        if self.popouts.contains_key(&module) {
            self.focus_popout(module, cx);
            return;
        }
        if self
            .secondary_route
            .is_some_and(|sec| sec.module() == module)
        {
            self.secondary_route = None;
        }
        self.activate_route_entity(route, window, cx);
        let content = self.module_view(module, cx);
        popout::set_shell_mode(&self.shell_modes, module, ShellMode::PopoutWindow);
        let weak_self = cx.entity().downgrade();
        if let Some(handle) = popout::open_popout_window(module, content, weak_self, cx) {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            if module == ModuleKind::Web
                && let Some(raw_handle) = handle.raw_handle
                && let Some(web) = self.web.clone()
            {
                web.update(cx, |w, cx| {
                    w.reparent_sessions_to_window(raw_handle, false, cx);
                });
            }
            self.popouts.insert(module, handle);
            // If the main window was displaying the module that just popped out, switch
            // the main window to a recent non-popped route so it never lands on a dead-end
            // placeholder without navigation chrome.
            if self.route.module() == module {
                let fallback = self
                    .route_back
                    .iter()
                    .rev()
                    .copied()
                    .find(|r| r.module() != module && !self.popouts.contains_key(&r.module()))
                    .unwrap_or_else(|| {
                        if module == ModuleKind::Agent {
                            Route::Api(glint_api::Page::Requests)
                        } else {
                            Route::Agent(glint_agent::Page::Chat)
                        }
                    });
                if !self.popouts.contains_key(&fallback.module()) {
                    self.activate_route_entity(fallback, window, cx);
                    self.set_route_and_persist(fallback, false, cx);
                }
            }
            self.sync_shell_modes(cx);
            self.persist_layout_state();
            self.sync_navigation(cx);
            cx.notify();
        } else {
            self.sync_shell_modes(cx);
        }
    }

    pub(crate) fn focus_popout(&self, module: ModuleKind, cx: &mut App) {
        if let Some(handle) = self.popouts.get(&module) {
            let _ = handle.window.update(cx, |_, window, _| {
                window.activate_window();
            });
        }
    }

    pub(crate) fn recall_popout(
        &mut self,
        module: ModuleKind,
        _window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if module == ModuleKind::Web
            && let Some(raw_handle) = self.main_window_handle
            && let Some(web) = self.web.clone()
        {
            // Rescue child WebView HWNDs back to the main window BEFORE closing the
            // popout window so Win32 DestroyWindow does not destroy live sessions.
            web.update(cx, |w, cx| {
                w.reparent_sessions_to_window(raw_handle, true, cx);
            });
        }
        if let Some(handle) = self.popouts.remove(&module) {
            let _ = handle.window.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
        self.sync_shell_modes(cx);
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn on_popout_closed(&mut self, module: ModuleKind, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if module == ModuleKind::Web
            && let Some(raw_handle) = self.main_window_handle
            && let Some(web) = self.web.clone()
        {
            web.update(cx, |w, cx| {
                w.reparent_sessions_to_window(raw_handle, true, cx);
            });
        }
        if self.popouts.remove(&module).is_some() {
            self.sync_shell_modes(cx);
            self.sync_navigation(cx);
            cx.notify();
        }
    }

    pub(super) fn close_all_popouts(&mut self, cx: &mut App) {
        let handles: Vec<_> = self.popouts.drain().map(|(_, h)| h).collect();
        for handle in handles {
            let _ = handle.window.update(cx, |_, window, _| {
                window.remove_window();
            });
        }
    }

    pub(super) fn render_popped_placeholder(&self, module: ModuleKind, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme(cx);
        let p = theme.palette();
        div()
            .size_full()
            .bg(rgb(p.workspace))
            .child(
                gpui_glint::components::EmptyState::new(format!("「{}」已在独立窗口中打开", module.label()))
                    .icon(Icon::External)
                    .description("为保持状态同步与零冲突，同一模块不会在两个窗口重复挂载。")
                    .card(true)
                    .theme(theme)
                    .action(
                        Button::new("置前显示")
                            .kind(ButtonKind::Glass)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.focus_popout(module, cx);
                            })),
                    )
                    .action(
                        Button::new("收回主窗口")
                            .kind(ButtonKind::Primary)
                            .size(ButtonSize::Small)
                            .theme(theme)
                            .render()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recall_popout(module, Some(window), cx);
                            })),
                    )
                    .render(),
            )
            .into_any_element()
    }

    pub(super) fn render_pane_content(&mut self, route: Route, cx: &mut Context<Self>) -> AnyElement {
        let module = route.module();
        if self.popouts.contains_key(&module) {
            return self.render_popped_placeholder(module, cx);
        }
        self.module_view(module, cx).into_any_element()
    }

    pub(super) fn render_split_view(&mut self, sec_route: Route, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme(cx);
        let p = theme.palette();
        let ratio = self.split_ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        let split_bounds_w = self.split_bounds_width.clone();
        let has_wallpaper = theme.has_wallpaper();

        let topbar = div()
            .w_full()
            .h(px(42.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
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
                                region.on_mouse_down(MouseButton::Left, |event, window, _| {
                                    if event.click_count == 2 {
                                        window.zoom_window();
                                    } else {
                                        window.start_window_move();
                                    }
                                })
                            })
                            .child("Glint Workbench"),
                    )
                    .child(self.route_indicator.clone()),
            )
            .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag))
            .when_some(self.task_menu_slot.get(), |bar, tasks| {
                bar.child(div().flex_shrink_0().pr_3().child(tasks))
            });

        let primary_el = self.render_pane_content(self.route, cx);
        let secondary_el = self.render_pane_content(sec_route, cx);

        let divider = div()
            .w(px(6.))
            .h_full()
            .py(px(6.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                ResizableDivider::horizontal("wb-split-divider")
                    .overlay(true)
                    .thickness(6.)
                    .theme(theme)
                    .dragging(self.split_resizing.is_some())
                    .render()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                            this.split_resizing = Some((event.position.x, this.split_ratio));
                            cx.stop_propagation();
                        }),
                    ),
            );

        let panes = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .overflow_hidden()
            .child(
                gpui::canvas(
                    move |bounds, _, _| {
                        let w = f32::from(bounds.size.width);
                        if w > 100.0 {
                            split_bounds_w.set(w);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w(gpui::relative(ratio))
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(primary_el),
            )
            .child(divider)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(secondary_el),
            );

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(rgb(p.canvas))
            .text_color(rgb(p.text))
            .when(has_wallpaper, |root| {
                root.child(gpui_glint::components::wallpaper(theme))
            })
            .child(topbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .child(
                        div()
                            .w(px(46.))
                            .h_full()
                            .flex_shrink_0()
                            .child(self.navigation.clone()),
                    )
                    .child(panes),
            )
            .into_any_element()
    }
}
