use super::*;

impl Workbench {
    pub(super) fn navigate_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replay(false, window, cx);
    }

    pub(super) fn navigate_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replay(true, window, cx);
    }

    fn replay(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(target) = self.platform.history.step(forward) {
            self.navigate_to(target, false, window, cx);
        }
    }

    pub(super) fn navigate_to(
        &mut self,
        target: Destination,
        record: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Destination::Route(next) => {
                if self.popouts.contains_key(&next.module()) {
                    self.activate_route_entity(next, window, cx);
                    self.focus_popout(next.module(), cx);
                    return;
                }
                if !self
                    .panes
                    .secondary
                    .is_some_and(|sec| sec.module() == next.module())
                {
                    self.deactivate_leaving_route(next, window, cx);
                }
                self.activate_route_entity(next, window, cx);
                self.set_route_and_persist(next, record, cx);
            }
            Destination::Item(id) => {
                if !self.platform.tabs.activate_item(id) {
                    return;
                }
                self.enter_workspace(target, record, window, cx);
            }
            Destination::Workspace => {
                self.enter_workspace(
                    Destination::workspace(&self.platform.tabs),
                    record,
                    window,
                    cx,
                );
            }
        }
        self.sync_navigation(cx);
        self.sync_web_occlusion(cx);
        cx.notify();
    }

    fn enter_workspace(
        &mut self,
        target: Destination,
        record: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "api")]
        if !self.platform.history.in_workspace()
            && self.is_route_visible_in_main(Route::Api(glint_api::Page::Requests))
            && !self.popouts.contains_key(&ModuleKind::Api)
        {
            self.api.update(cx, |api, cx| api.deactivate(window, cx));
        }
        self.platform.history.select(target, record);
        self.split_resizing = None;
        tab_bar_ui::focus_workspace(self, window, cx);
    }

    pub(super) fn render_destination(
        &mut self,
        theme: ThemePreset,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui::AnimationExt as _;
        match self.platform.history.current {
            Destination::Workspace | Destination::Item(_) => {
                tab_bar_ui::render_workspace(self, theme, cx)
            }
            Destination::Route(route) => {
                if let Some(secondary) = self.panes.secondary {
                    return self.render_split_view(secondary, cx);
                }
                #[cfg(feature = "web")]
                if matches!(route, Route::Web) {
                    return self.render_pane_content(route, cx);
                }
                div()
                    .size_full()
                    .child(self.render_pane_content(route, cx))
                    .with_animation(
                        ("workbench-route-enter", route.module() as usize),
                        gpui::Animation::new(std::time::Duration::from_millis(110))
                            .with_easing(gpui::ease_out_quint()),
                        |view, t| view.opacity(0.88 + 0.12 * t),
                    )
                    .into_any_element()
            }
        }
    }

    pub(super) fn sync_shell_modes(&self, cx: &mut Context<Self>) {
        self.sync_web_occlusion(cx);
        let is_split = self.panes.secondary.is_some();
        let sec_route = self.panes.secondary.unwrap_or(self.panes.primary);
        for descriptor in navigation::MODULES {
            let kind = descriptor.home.module();
            let mode = if self.popouts.contains_key(&kind) {
                ShellMode::PopoutWindow
            } else if is_split {
                if self.panes.primary.module() == kind {
                    ShellMode::SplitPrimary(self.panes.primary)
                } else {
                    ShellMode::SplitSecondary(sec_route)
                }
            } else {
                ShellMode::FullMain
            };
            popout::set_shell_mode(&self.shell_modes, kind, mode);
        }
        #[cfg(feature = "agent")]
        self.agent.update(cx, |agent, cx| {
            agent.set_host_split_pane(is_split, cx);
        });
        #[cfg(feature = "db")]
        if let Some(db) = self.views.get::<glint_db::DbWorkspace>(ModuleKind::Db) {
            db.update(cx, |db, cx| db.set_host_split_pane(is_split, cx));
        }
        #[cfg(not(any(feature = "agent", feature = "db")))]
        let _ = (is_split, cx);
    }

    #[allow(dead_code)]
    pub(super) fn is_route_visible_in_main(&self, route: Route) -> bool {
        self.panes.primary.module() == route.module()
            || self.panes.secondary
                .is_some_and(|sec| sec.module() == route.module())
    }

    pub(super) fn persist_layout_state(&mut self) {
        self.persisted_state.last_route = Some(state::route_to_id(self.panes.primary).to_owned());
        self.persisted_state.secondary_route = self.panes.secondary
            .map(|r| state::route_to_id(r).to_owned());
        self.persisted_state.split_ratio = Some(self.panes.ratio());
        state::save(&self.persisted_state);
    }

    pub(super) fn show_routes(&mut self, cx: &mut Context<Self>) {
        if self.platform.history.in_workspace() {
            self.platform.history.select(Destination::Route(self.panes.primary), true);
            self.platform.split_drag = None;
            self.sync_web_occlusion(cx);
            cx.notify();
        }
    }

    pub(crate) fn set_route_and_persist(
        &mut self,
        route: Route,
        record_history: bool,
        cx: &mut Context<Self>,
    ) {
        let leaving_tabs = self.platform.history.in_workspace();
        self.platform.history.select(Destination::Route(route), record_history);
        self.sync_route_and_persist(route, false, cx);
        if leaving_tabs {
            self.platform.split_drag = None;
            self.sync_web_occlusion(cx);
            cx.notify();
        }
    }

    // Background model notifications must not steal the visible surface.
    pub(super) fn sync_route_and_persist(
        &mut self,
        route: Route,
        record_history: bool,
        cx: &mut Context<Self>,
    ) {
        // Commands, history and direct file opens all share the same single-mount rule.
        if self.panes.secondary.is_some_and(|other| other.module() == route.module()) {
            self.panes.secondary = (self.panes.primary.module() != route.module())
                .then_some(self.panes.primary);
        }
        if !self.platform.history.in_workspace() {
            self.platform.history.select(Destination::Route(route), record_history);
        }
        if self.panes.navigate(route, false) {
            self.sync_shell_modes(cx);
            self.persist_layout_state();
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
        #[cfg(feature = "web")]
        if let Some(web) = self.views.get::<glint_web::WebWorkspace>(ModuleKind::Web) {
            let state = glint_web::WebHostState {
                in_main_pane: !self.platform.history.in_workspace() && self.is_route_visible_in_main(Route::Web),
                in_popout: self.popouts.contains_key(&ModuleKind::Web),
                main_overlay: self.tasks_menu_open
                    || self.customizer_open
                    || self.rail_menu.is_some()
                    || self.secondary_picker.is_some()
                    || self.platform.pending_close.is_some()
                    || self.switcher.read(cx).is_open(),
            };
            web.update(cx, |web, cx| web.set_host_state(state, cx));
        }
        #[cfg(not(feature = "web"))]
        let _ = cx;
    }

    pub(crate) fn deactivate_leaving_route(
        &self,
        next: Route,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let _ = window;
        #[cfg(feature = "api")]
        {
            let secondary_is_api = self.panes.secondary
                .is_some_and(|sec| matches!(sec, Route::Api(_)));
            let api_popped = self.popouts.contains_key(&ModuleKind::Api);
            if matches!(self.panes.primary, Route::Api(_))
                && !matches!(next, Route::Api(_))
                && !secondary_is_api
                && !api_popped
            {
                self.api.update(cx, |api, cx| api.deactivate(window, cx));
            }
        }
        let secondary_is_settings = self.panes.secondary
            .is_some_and(|sec| matches!(sec, Route::Settings));
        let settings_popped = self.popouts.contains_key(&ModuleKind::Settings);
        if matches!(self.panes.primary, Route::Settings)
            && !matches!(next, Route::Settings)
            && !secondary_is_settings
            && !settings_popped
            && let Some(settings) = self.views.get::<settings_ui::SettingsWorkspace>(ModuleKind::Settings)
        {
            settings.update(cx, |settings, cx| settings.deactivate(cx));
        }
    }

    pub(super) fn activate_route_entity(&mut self, target: Route, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            #[cfg(feature = "api")]
            Route::Api(page) => {
                self.api
                    .update(cx, |api, cx| api.navigate(page, window, cx));
            }
            #[cfg(feature = "agent")]
            Route::Agent(page) => {
                self.agent
                    .update(cx, |agent, cx| agent.navigate(page, window, cx));
            }
            #[cfg(feature = "db")]
            Route::Db => {
                self.module_entity::<glint_db::DbWorkspace>(ModuleKind::Db, cx);
            }
            #[cfg(feature = "markdown")]
            Route::Markdown => {
                let focus = self.module_entity::<application::markdown::MarkdownWorkspace>(ModuleKind::Markdown, cx).read(cx).focus.clone();
                window.focus(&focus, cx);
            }
            #[cfg(feature = "req")]
            Route::Requirements => {
                self.module_entity::<glint_req::ReqWorkspace>(ModuleKind::Requirements, cx);
            }
            #[cfg(feature = "review")]
            Route::Review => {
                let review = self.module_entity::<glint_review::ReviewWorkspace>(ModuleKind::Review, cx);
                review.update(cx, |review, cx| {
                    review.reload_ai_config(cx);
                    review.sync_active_project(cx);
                });
            }
            #[cfg(feature = "apps")]
            Route::Apps => {
                self.module_entity::<glint_app::Applications>(ModuleKind::Apps, cx);
            }
            #[cfg(all(feature = "vault", not(feature = "api")))]
            Route::Vault => {
                self.module_entity::<glint_vault::VaultPage>(ModuleKind::Vault, cx);
            }
            Route::Plugins => {
                self.module_entity::<glint_plugin_host::PluginWorkspace>(ModuleKind::Plugins, cx).update(cx, |page, cx| page.open(cx));
            }
            #[cfg(feature = "web")]
            Route::Web => {
                self.module_entity::<glint_web::WebWorkspace>(ModuleKind::Web, cx);
            }
            Route::Settings => {
                let settings = self.module_entity::<settings_ui::SettingsWorkspace>(ModuleKind::Settings, cx);
                #[cfg(feature = "review")]
                self.sync_review_model_options(cx);
                settings.update(cx, |settings, cx| settings.activate(window, cx));
            }
        }
    }

    pub(crate) fn open_in_split(&mut self, target: Route, window: &mut Window, cx: &mut Context<Self>) {
        self.show_routes(cx);
        let split = self.panes.primary.split_with(target);
        #[cfg(feature = "agent")]
        if split == navigation::SplitTarget::ProjectAgent {
            if self.panes.secondary.is_some() {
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
        if split == navigation::SplitTarget::Navigate {
            self.dispatch(Action::Navigate(target), window, cx);
            return;
        }
        if self.popouts.contains_key(&target.module()) {
            self.recall_popout(target.module(), Some(window), cx);
        }
        self.activate_route_entity(target, window, cx);
        let old_secondary = self.panes.secondary;
        self.panes.secondary = Some(target);
        #[cfg(feature = "api")]
        if let Some(old @ Route::Api(_)) = old_secondary
            && old.module() != target.module()
            && !self.is_route_visible_in_main(old)
            && !self.popouts.contains_key(&old.module())
        {
            self.api.update(cx, |api, cx| api.deactivate(window, cx));
        }
        #[cfg(not(feature = "api"))]
        let _ = old_secondary;
        self.sync_shell_modes(cx);
        self.persist_layout_state();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn close_split(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(closed) = self.panes.secondary.take() else {
            return;
        };
        #[cfg(feature = "api")]
        if matches!(closed, Route::Api(_))
            && !self.is_route_visible_in_main(closed)
            && !self.popouts.contains_key(&closed.module())
        {
            self.api.update(cx, |api, cx| api.deactivate(window, cx));
        }
        #[cfg(not(feature = "api"))]
        let _ = (closed, window);
        self.sync_shell_modes(cx);
        self.persist_layout_state();
        self.sync_navigation(cx);
        cx.notify();
    }

    pub(crate) fn toggle_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.secondary.is_some() {
            self.close_split(window, cx);
            return;
        }
        #[cfg(feature = "agent")]
        if self.panes.primary == Route::Agent(glint_agent::Page::Projects)
            && self.agent.read(cx).project_agent_open()
        {
            self.agent.update(cx, |agent, cx| {
                agent.set_project_agent_open(false, Some(window), cx);
            });
            return;
        }
        #[cfg(feature = "agent")]
        if self.panes.primary == Route::Agent(glint_agent::Page::Chat) {
            self.open_in_split(Route::Agent(glint_agent::Page::Projects), window, cx);
            return;
        }
        let target = self
            .platform.history.recent_routes()
            .iter()
            .rev()
            .copied()
            .find(|r| r.module() != self.panes.primary.module())
            .unwrap_or_else(|| self.panes.primary.module().descriptor().split_fallback);
        self.open_in_split(target, window, cx);
    }

    pub(crate) fn swap_split_panes(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.panes.swap() {
            self.set_route_and_persist(self.panes.primary, true, cx);
            self.sync_shell_modes(cx);
            self.persist_layout_state();
            self.sync_navigation(cx);
            cx.notify();
        }
    }

    pub(super) fn module_view(&mut self, module: ModuleKind, cx: &mut Context<Self>) -> AnyView {
        let (view, created) = self.views.mount(module, cx).expect("registered module");
        if created {
            self.on_module_mounted(module, cx);
        }
        view
    }

    pub(super) fn module_entity<T: 'static>(&mut self, module: ModuleKind, cx: &mut Context<Self>) -> Entity<T> {
        self.module_view(module, cx).downcast::<T>().unwrap_or_else(|_| {
            panic!("wrong view type for {}: expected {}", module.descriptor().id, std::any::type_name::<T>())
        })
    }

    pub(crate) fn popout_route(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        let module = route.module();
        if self.popouts.contains_key(&module) {
            self.focus_popout(module, cx);
            return;
        }
        if self.panes.secondary
            .is_some_and(|sec| sec.module() == module)
        {
            self.panes.secondary = None;
        }
        self.activate_route_entity(route, window, cx);
        let content = self.module_view(module, cx);
        popout::set_shell_mode(&self.shell_modes, module, ShellMode::PopoutWindow);
        let weak_self = cx.entity().downgrade();
        if let Some(handle) = popout::open_popout_window(module, content, weak_self, cx) {
            #[cfg(all(feature = "webview", feature = "web", any(target_os = "macos", target_os = "windows")))]
            if module == ModuleKind::Web
                && let Some(raw_handle) = handle.raw_handle
                && let Some(web) = self.views.get::<glint_web::WebWorkspace>(ModuleKind::Web)
            {
                web.update(cx, |w, cx| {
                    w.reparent_sessions_to_window(raw_handle, cx);
                });
            }
            self.popouts.insert(module, handle);
            self.platform.history.forget_module(module);
            // If the main window was displaying the module that just popped out, switch
            // the main window to a recent non-popped route so it never lands on a dead-end
            // placeholder without navigation chrome.
            if self.panes.primary.module() == module
                && let Some(fallback) = navigation::popout_fallback(
                    &self.platform.history.recent_routes(),
                    self.panes.secondary,
                    |kind| self.popouts.contains_key(&kind),
                )
            {
                if self.panes.secondary == Some(fallback) {
                    self.panes.secondary = None;
                }
                self.activate_route_entity(fallback, window, cx);
                self.set_route_and_persist(fallback, false, cx);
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

    // Rescue native children before DestroyWindow destroys the popout's HWND tree.
    #[cfg(all(feature = "webview", feature = "web", any(target_os = "macos", target_os = "windows")))]
    fn restore_native_children(&self, module: ModuleKind, cx: &mut App) {
        if module == ModuleKind::Web
            && self.popouts.contains_key(&module)
            && let Some(raw_handle) = self.main_window_handle
            && let Some(web) = self.views.get::<glint_web::WebWorkspace>(ModuleKind::Web)
        {
            web.update(cx, |web, cx| web.reparent_sessions_to_window(raw_handle, cx));
        }
    }

    pub(crate) fn recall_popout(
        &mut self,
        module: ModuleKind,
        _window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(feature = "webview", feature = "web", any(target_os = "macos", target_os = "windows")))]
        self.restore_native_children(module, cx);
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
        #[cfg(all(feature = "webview", feature = "web", any(target_os = "macos", target_os = "windows")))]
        self.restore_native_children(module, cx);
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
        let ratio = self.panes.ratio();
        let split_bounds_w = self.split_bounds_width.clone();
        let primary_el = self.render_pane_content(self.panes.primary, cx);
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
                            this.split_resizing = Some((event.position.x, this.panes.ratio()));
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

        self.render_workspace_shell(
            panes.into_any_element(),
            self.route_indicator.clone().into_any_element(),
            theme,
        )
    }

    pub(super) fn render_workspace_shell(
        &self,
        panes: AnyElement,
        controls: AnyElement,
        theme: ThemePreset,
    ) -> AnyElement {
        let p = theme.palette();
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
                    .child(controls),
            )
            .child(div().flex_1().h_full().window_control_area(gpui::WindowControlArea::Drag))
            .when_some(self.task_menu_slot.get(), |bar, tasks| {
                bar.child(div().flex_shrink_0().pr_3().child(tasks))
            });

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
