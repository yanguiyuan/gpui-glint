//! Generic floating-island workbench layout container.
//!
//! [`IslandLayout`] manages a topbar, leftmost icon sidebar, bottom statusbar, and four
//! resizable main slots ([`MainLeftPanel`], [`MainCenterPanel`], [`MainBottomPanel`],
//! [`MainRightPanel`]). Feature views plug in via [`IslandViewContributor`] or direct
//! registration methods, communicate across panels via GPUI actions through
//! [`ActionDispatcher`], and consume abstract service traits via [`ServiceRegistry`].

mod actions;
mod animation;
mod commands;
mod registry;
mod render;
mod services;
#[cfg(test)]
mod tests;

pub use actions::{
    ActionDispatcher, ActivatePanel, CloseCommandPalette, CloseOverlay, ClosePanel,
    CloseTopOverlay, OpenCommandPalette, OpenOverlay, OverlayPlacement, PanelSlot,
    ResetLayoutSizes, ResizePanelSlot, RunCommand, SelectSidebarItem, SetAnimationsEnabled,
    SetPanelSlotVisible, ToggleCommandPalette, ToggleOverlay, TogglePanelSlot,
};
pub use animation::{IslandAnimationConfig, PanelEasing};
pub use commands::{CommandHandler, ISLAND_LAYOUT_KEY_CONTEXT, LayoutCommand, Shortcut};
pub use registry::{
    DrawerEdge, IconSidebarGroup, IconSidebarItem, IslandRegistrar, IslandViewContext,
    IslandViewContributor, MainBottomPanel, MainCenterPanel, MainLeftPanel, MainRightPanel,
    OverlayKind, OverlayPanel, PanelDescriptor, SlotContent, StatusBarAlign, StatusBarItem,
    TopBarAlign, TopBarItem,
};
pub use services::{
    DatabaseService, DbQueryResult, DbRow, DbValue, HttpMethod, KeyValueService, NetworkFetch,
    NetworkResponse, NetworkService, ServiceError, ServiceFuture, ServiceRegistry,
};

use crate::components::{CommandItem, CommandPalette, CommandPaletteEvent};
use crate::theme::ThemePreset;
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding, Pixels,
    Point, ScrollHandle, SharedString, Subscription, Window,
};
use animation::{
    DockTransition, DockTransitionKind, PanelSwitchTransition, scaled_transition_duration,
    slot_index,
};
use commands::{PreparedCommandExecution, bind_command_shortcuts, unbind_command_shortcuts};
use registry::IslandRegistryState;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

/// Configuration for [`IslandLayout`] chrome, initial sizes, and resize constraints.
#[derive(Clone, Debug)]
pub struct IslandLayoutConfig {
    pub topbar_height: f32,
    pub statusbar_height: f32,
    pub icon_sidebar_width: f32,
    pub show_topbar: bool,
    pub show_icon_sidebar: bool,
    pub show_statusbar: bool,
    pub statusbar_full_width: bool,
    pub bottom_spans_full_width: bool,
    pub left_default_width: f32,
    pub left_min_width: f32,
    pub left_max_width: f32,
    pub right_default_width: f32,
    pub right_min_width: f32,
    pub right_max_width: f32,
    pub bottom_default_height: f32,
    pub bottom_min_height: f32,
    pub bottom_max_height: f32,
    pub center_min_width: f32,
    pub center_min_height: f32,
    pub show_center_tabs: bool,
    pub embedded: bool,
    pub window_controls: bool,
    pub traffic_light_padding: bool,
    pub theme: Option<ThemePreset>,
    pub animations: IslandAnimationConfig,
    pub enable_command_palette: bool,
    pub command_palette_shortcut: Option<Shortcut>,
    pub command_palette_placeholder: SharedString,
}

impl Default for IslandLayoutConfig {
    fn default() -> Self {
        Self {
            topbar_height: 42.0,
            statusbar_height: 24.0,
            icon_sidebar_width: 46.0,
            show_topbar: true,
            show_icon_sidebar: true,
            show_statusbar: true,
            statusbar_full_width: true,
            bottom_spans_full_width: false,
            left_default_width: 260.0,
            left_min_width: 160.0,
            left_max_width: 520.0,
            right_default_width: 320.0,
            right_min_width: 200.0,
            right_max_width: 600.0,
            bottom_default_height: 220.0,
            bottom_min_height: 120.0,
            bottom_max_height: 520.0,
            center_min_width: 240.0,
            center_min_height: 160.0,
            show_center_tabs: true,
            embedded: false,
            window_controls: cfg!(target_os = "windows"),
            traffic_light_padding: cfg!(target_os = "macos"),
            theme: None,
            animations: IslandAnimationConfig::default(),
            enable_command_palette: true,
            command_palette_shortcut: Some(Shortcut::primary_shift("p")),
            command_palette_placeholder: "搜索命令或操作…".into(),
        }
    }
}

impl IslandLayoutConfig {
    /// Builds `TitlebarOptions` that hide the native OS titlebar chrome and merge
    /// macOS traffic lights vertically centered into [`IslandLayout`]'s TopBar.
    pub fn titlebar_options(&self, title: impl Into<SharedString>) -> gpui::TitlebarOptions {
        let traffic_y = ((self.topbar_height - 14.0) * 0.5).max(8.0);
        gpui::TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(gpui::px(16.0), gpui::px(traffic_y))),
        }
    }

    /// Builds `WindowOptions` preconfigured to hide the native OS titlebar for this layout.
    pub fn window_options(
        &self,
        title: impl Into<SharedString>,
        bounds: gpui::WindowBounds,
    ) -> gpui::WindowOptions {
        gpui::WindowOptions {
            window_bounds: Some(bounds),
            titlebar: Some(self.titlebar_options(title)),
            ..Default::default()
        }
    }
}

/// Serializable snapshot of an [`IslandLayout`]'s sizes, visibility, and active selections.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct IslandLayoutSnapshot {
    pub left_width: f32,
    pub right_width: f32,
    pub bottom_height: f32,
    pub left_visible: bool,
    pub right_visible: bool,
    pub bottom_visible: bool,
    pub active_left: Option<String>,
    pub active_center: Option<String>,
    pub active_bottom: Option<String>,
    pub active_right: Option<String>,
    pub selected_sidebar_id: Option<String>,
}

/// Events emitted by [`IslandLayout`] so hosts can persist state or react to layout changes.
#[derive(Clone, Debug, PartialEq)]
pub enum IslandLayoutEvent {
    PanelActivated { slot: PanelSlot, panel_id: SharedString },
    PanelClosed { slot: PanelSlot, panel_id: SharedString },
    SlotVisibilityChanged { slot: PanelSlot, visible: bool },
    PanelResized { slot: PanelSlot, size: f32 },
    PanelResizeEnded { slot: PanelSlot, size: f32 },
    SidebarItemSelected { item_id: SharedString },
    OverlayOpened { overlay_id: SharedString },
    OverlayClosed { overlay_id: SharedString },
    CommandExecuted { command_id: SharedString },
}

struct ActiveOverlay {
    id: SharedString,
    anchor: Option<Point<Pixels>>,
    placement: Option<OverlayPlacement>,
    enter_generation: Option<u64>,
    enter_duration: Duration,
    _enter_task: Option<gpui::Task<()>>,
}

struct ClosingOverlay {
    id: SharedString,
    anchor: Option<Point<Pixels>>,
    placement: Option<OverlayPlacement>,
    generation: u64,
    duration: Duration,
    _task: gpui::Task<()>,
}

#[derive(Clone, Copy, Debug)]
struct ActiveResize {
    slot: PanelSlot,
    start_pos: f32,
    start_size: f32,
}

/// Dockable workbench layout container with TopBar, IconSidebar, StatusBar,
/// and four resizable panel slots (`MainLeft`, `MainCenter`, `MainBottom`, `MainRight`).
pub struct IslandLayout {
    config: IslandLayoutConfig,
    services: ServiceRegistry,
    actions: ActionDispatcher,
    registry: IslandRegistryState,
    focus_handle: FocusHandle,
    rail_scroll: ScrollHandle,
    active_left: Option<SharedString>,
    active_center: Option<SharedString>,
    active_bottom: Option<SharedString>,
    active_right: Option<SharedString>,
    left_visible: bool,
    bottom_visible: bool,
    right_visible: bool,
    left_visible_explicit: bool,
    bottom_visible_explicit: bool,
    right_visible_explicit: bool,
    selected_sidebar_id: Option<SharedString>,
    left_width: f32,
    right_width: f32,
    bottom_height: f32,
    active_resize: Option<ActiveResize>,
    open_overlays: Vec<ActiveOverlay>,
    closing_overlays: Vec<ClosingOverlay>,
    anim_seq: u64,
    dock_transitions: [Option<DockTransition>; 4],
    switch_transitions: [Option<PanelSwitchTransition>; 4],
    command_palette: Option<Entity<CommandPalette>>,
    palette_open: bool,
    workspace_bounds: Rc<Cell<(f32, f32)>>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for IslandLayout {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl EventEmitter<IslandLayoutEvent> for IslandLayout {}

impl IslandLayout {
    /// Builds `WindowOptions` with the native OS titlebar hidden and traffic lights
    /// aligned to `config.topbar_height`.
    pub fn window_options(
        config: &IslandLayoutConfig,
        title: impl Into<SharedString>,
        bounds: gpui::WindowBounds,
    ) -> gpui::WindowOptions {
        config.window_options(title, bounds)
    }

    pub fn new(services: ServiceRegistry, cx: &mut Context<Self>) -> Self {
        Self::with_config(IslandLayoutConfig::default(), services, cx)
    }

    pub fn with_config(
        config: IslandLayoutConfig,
        services: ServiceRegistry,
        cx: &mut Context<Self>,
    ) -> Self {
        let actions = ActionDispatcher::new();
        let left_width = config
            .left_default_width
            .clamp(config.left_min_width, config.left_max_width);
        let right_width = config
            .right_default_width
            .clamp(config.right_min_width, config.right_max_width);
        let bottom_height = config
            .bottom_default_height
            .clamp(config.bottom_min_height, config.bottom_max_height);

        let weak = cx.entity().downgrade();
        actions.on_action::<ActivatePanel>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.activate_panel(action.panel_id.clone(), cx);
                });
            }
        });
        actions.on_action::<ClosePanel>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.close_panel(action.panel_id.as_ref(), cx);
                });
            }
        });
        actions.on_action::<TogglePanelSlot>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.toggle_slot(action.slot, cx);
                });
            }
        });
        actions.on_action::<SetPanelSlotVisible>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_slot_visible(action.slot, action.visible, cx);
                });
            }
        });
        actions.on_action::<ResizePanelSlot>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_slot_size(action.slot, action.size, cx);
                });
            }
        });
        actions.on_action::<ResetLayoutSizes>({
            let weak = weak.clone();
            move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.reset_sizes(cx);
                });
            }
        });
        actions.on_action::<SelectSidebarItem>({
            let weak = weak.clone();
            move |action, window, cx| {
                let pending = weak
                    .update(cx, |this, cx| {
                        this.prepare_sidebar_selection(action.item_id.clone(), cx)
                    })
                    .ok()
                    .flatten();
                if let Some((dispatcher, action)) = pending {
                    dispatcher.dispatch_boxed(action.as_ref(), window, cx);
                }
            }
        });
        actions.on_action::<OpenOverlay>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_overlay(
                        action.overlay_id.clone(),
                        action.anchor,
                        action.placement,
                        cx,
                    );
                });
            }
        });
        actions.on_action::<CloseOverlay>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.close_overlay(action.overlay_id.as_ref(), cx);
                });
            }
        });
        actions.on_action::<ToggleOverlay>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.toggle_overlay(
                        action.overlay_id.clone(),
                        action.anchor,
                        action.placement,
                        cx,
                    );
                });
            }
        });
        actions.on_action::<CloseTopOverlay>({
            let weak = weak.clone();
            move |_, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.close_top_overlay(cx);
                });
            }
        });
        actions.on_action::<SetAnimationsEnabled>({
            let weak = weak.clone();
            move |action, _, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.set_animations_enabled(action.enabled, cx);
                });
            }
        });
        actions.on_action::<RunCommand>({
            let weak = weak.clone();
            move |action, window, cx| {
                let pending = weak
                    .update(cx, |this, cx| {
                        this.prepare_command_execution(action.command_id.as_ref(), cx)
                    })
                    .ok()
                    .flatten();
                if let Some(exec) = pending {
                    exec.run(window, cx);
                }
            }
        });
        actions.on_action::<OpenCommandPalette>({
            let weak = weak.clone();
            move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.open_command_palette(window, cx);
                });
            }
        });
        actions.on_action::<CloseCommandPalette>({
            let weak = weak.clone();
            move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.close_command_palette(window, cx);
                });
            }
        });
        actions.on_action::<ToggleCommandPalette>({
            let weak = weak.clone();
            move |_, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.toggle_command_palette(window, cx);
                });
            }
        });

        if config.enable_command_palette
            && let Some(shortcut) = &config.command_palette_shortcut
            && shortcut.validate().is_ok()
        {
            cx.bind_keys([KeyBinding::new(
                shortcut.keystrokes.as_ref(),
                ToggleCommandPalette,
                shortcut.context.as_deref(),
            )]);
        }

        Self {
            config,
            services,
            actions,
            registry: IslandRegistryState::default(),
            focus_handle: cx.focus_handle(),
            rail_scroll: ScrollHandle::new(),
            active_left: None,
            active_center: None,
            active_bottom: None,
            active_right: None,
            left_visible: false,
            bottom_visible: false,
            right_visible: false,
            left_visible_explicit: false,
            bottom_visible_explicit: false,
            right_visible_explicit: false,
            selected_sidebar_id: None,
            left_width,
            right_width,
            bottom_height,
            active_resize: None,
            open_overlays: Vec::new(),
            closing_overlays: Vec::new(),
            anim_seq: 1,
            dock_transitions: [None, None, None, None],
            switch_transitions: [None, None, None, None],
            command_palette: None,
            palette_open: false,
            workspace_bounds: Rc::new(Cell::new((0.0, 0.0))),
            _subscriptions: Vec::new(),
        }
    }

    pub fn services(&self) -> &ServiceRegistry {
        &self.services
    }

    pub fn actions(&self) -> &ActionDispatcher {
        &self.actions
    }

    pub fn config(&self) -> &IslandLayoutConfig {
        &self.config
    }

    pub fn set_theme(&mut self, theme: Option<ThemePreset>, cx: &mut Context<Self>) {
        if self.config.theme != theme {
            self.config.theme = theme;
            cx.notify();
        }
    }

    pub fn set_animation_config(
        &mut self,
        config: IslandAnimationConfig,
        cx: &mut Context<Self>,
    ) {
        self.config.animations = config;
        if !self.animations_active(cx) {
            self.clear_active_animations();
        }
        cx.notify();
    }

    pub fn set_animations_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.config.animations.enabled != enabled {
            self.config.animations.enabled = enabled;
            if !self.animations_active(cx) {
                self.clear_active_animations();
            }
            cx.notify();
        }
    }

    pub fn animations_active(&self, cx: &gpui::App) -> bool {
        self.config.animations.is_active(cx.reduce_motion())
    }

    pub fn is_slot_animating(&self, slot: PanelSlot) -> bool {
        let idx = slot_index(slot);
        self.dock_transitions[idx].is_some() || self.switch_transitions[idx].is_some()
    }

    pub fn is_overlay_animating(&self, overlay_id: &str) -> bool {
        self.open_overlays
            .iter()
            .any(|o| o.id.as_ref() == overlay_id && o.enter_generation.is_some())
            || self
                .closing_overlays
                .iter()
                .any(|o| o.id.as_ref() == overlay_id)
    }

    fn next_anim_gen(&mut self) -> u64 {
        let generation = self.anim_seq;
        self.anim_seq = self.anim_seq.wrapping_add(1).max(1);
        generation
    }

    fn clear_active_animations(&mut self) {
        self.dock_transitions = [None, None, None, None];
        self.switch_transitions = [None, None, None, None];
        self.closing_overlays.clear();
        for overlay in &mut self.open_overlays {
            overlay.enter_generation = None;
            overlay._enter_task = None;
        }
    }

    fn start_dock_transition(
        &mut self,
        slot: PanelSlot,
        kind: DockTransitionKind,
        cx: &mut Context<Self>,
    ) {
        let idx = slot_index(slot);
        let base_duration = match kind {
            DockTransitionKind::Opening => self.config.animations.dock_open_duration,
            DockTransitionKind::Closing => self.config.animations.dock_close_duration,
        };
        if !slot.is_dock()
            || !self.animations_active(cx)
            || self.active_resize.is_some()
            || base_duration.is_zero()
        {
            self.dock_transitions[idx] = None;
            return;
        }
        let easing = self.config.animations.easing;
        let to_factor = match kind {
            DockTransitionKind::Opening => 1.0,
            DockTransitionKind::Closing => 0.0,
        };
        let from_factor = self.dock_transitions[idx]
            .as_ref()
            .map(|tr| tr.current_factor(easing))
            .unwrap_or(match kind {
                DockTransitionKind::Opening => 0.0,
                DockTransitionKind::Closing => 1.0,
            });
        let duration = scaled_transition_duration(base_duration, from_factor, to_factor);
        if duration.is_zero() {
            self.dock_transitions[idx] = None;
            return;
        }
        let generation = self.next_anim_gen();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                if this.dock_transitions[idx]
                    .as_ref()
                    .is_some_and(|tr| tr.generation == generation)
                {
                    this.dock_transitions[idx] = None;
                    cx.notify();
                }
            });
        });
        self.dock_transitions[idx] = Some(DockTransition {
            kind,
            generation,
            duration,
            from_factor,
            to_factor,
            started_at: std::time::Instant::now(),
            _task: task,
        });
    }

    fn start_switch_transition(&mut self, slot: PanelSlot, cx: &mut Context<Self>) {
        let idx = slot_index(slot);
        let duration = self.config.animations.panel_switch_duration;
        if !self.animations_active(cx) || duration.is_zero() {
            self.switch_transitions[idx] = None;
            return;
        }
        let generation = self.next_anim_gen();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                if this.switch_transitions[idx]
                    .as_ref()
                    .is_some_and(|tr| tr.generation == generation)
                {
                    this.switch_transitions[idx] = None;
                    cx.notify();
                }
            });
        });
        self.switch_transitions[idx] = Some(PanelSwitchTransition {
            generation,
            duration,
            _task: task,
        });
    }

    fn dock_transition(&self, slot: PanelSlot) -> Option<&DockTransition> {
        self.dock_transitions[slot_index(slot)].as_ref()
    }

    fn switch_transition(&self, slot: PanelSlot) -> Option<&PanelSwitchTransition> {
        self.switch_transitions[slot_index(slot)].as_ref()
    }

    /// Registers a feature view contributor, passing it the shared [`ServiceRegistry`]
    /// and [`ActionDispatcher`] so it can construct its views and bind action handlers.
    pub fn register_view(
        &mut self,
        contributor: impl IslandViewContributor,
        cx: &mut Context<Self>,
    ) {
        let view_ctx = IslandViewContext {
            services: self.services.clone(),
            actions: self.actions.clone(),
        };
        let mut pending_panels = Vec::new();
        let mut pending_commands = Vec::new();
        {
            let mut registrar = IslandRegistrar::new(
                &mut self.registry,
                &self.actions,
                &mut pending_panels,
                &mut pending_commands,
            );
            contributor.register(&mut registrar, &view_ctx, cx);
        }
        for (slot, id, default_open) in pending_panels {
            self.apply_panel_registered(slot, id, default_open);
        }
        for (command_id, old_shortcuts, new_shortcuts) in pending_commands {
            if !old_shortcuts.is_empty() {
                unbind_command_shortcuts(&old_shortcuts, cx);
            }
            let _ = bind_command_shortcuts(&command_id, &new_shortcuts, cx);
        }
        cx.notify();
    }

    pub fn register_main_left(&mut self, panel: MainLeftPanel, cx: &mut Context<Self>) {
        self.register_panel(PanelSlot::MainLeft, panel.into_descriptor(), cx);
    }

    pub fn register_main_center(&mut self, panel: MainCenterPanel, cx: &mut Context<Self>) {
        self.register_panel(PanelSlot::MainCenter, panel.into_descriptor(), cx);
    }

    pub fn register_main_bottom(&mut self, panel: MainBottomPanel, cx: &mut Context<Self>) {
        self.register_panel(PanelSlot::MainBottom, panel.into_descriptor(), cx);
    }

    pub fn register_main_right(&mut self, panel: MainRightPanel, cx: &mut Context<Self>) {
        self.register_panel(PanelSlot::MainRight, panel.into_descriptor(), cx);
    }

    pub fn register_panel(
        &mut self,
        slot: PanelSlot,
        descriptor: PanelDescriptor,
        cx: &mut Context<Self>,
    ) {
        let id = descriptor.id.clone();
        let default_open = descriptor.default_open;
        self.registry.upsert_panel(slot, descriptor);
        self.apply_panel_registered(slot, id, default_open);
        cx.notify();
    }

    pub fn register_topbar(&mut self, item: TopBarItem, cx: &mut Context<Self>) {
        self.registry.upsert_topbar(item);
        cx.notify();
    }

    pub fn register_statusbar(&mut self, item: StatusBarItem, cx: &mut Context<Self>) {
        self.registry.upsert_statusbar(item);
        cx.notify();
    }

    pub fn register_icon_sidebar(&mut self, item: IconSidebarItem, cx: &mut Context<Self>) {
        self.registry.upsert_sidebar(item);
        cx.notify();
    }

    pub fn register_overlay(&mut self, overlay: OverlayPanel, cx: &mut Context<Self>) {
        self.registry.upsert_overlay(overlay);
        cx.notify();
    }

    pub fn unregister_overlay(&mut self, overlay_id: &str, cx: &mut Context<Self>) -> bool {
        let removed = self.registry.remove_overlay(overlay_id);
        self.closing_overlays.retain(|o| o.id.as_ref() != overlay_id);
        let was_open = self.close_overlay(overlay_id, cx);
        if removed {
            cx.notify();
        }
        removed || was_open
    }

    pub fn open_overlay(
        &mut self,
        overlay_id: impl Into<SharedString>,
        anchor: Option<Point<Pixels>>,
        placement: Option<OverlayPlacement>,
        cx: &mut Context<Self>,
    ) {
        let id = overlay_id.into();
        if self.registry.find_overlay(id.as_ref()).is_none() {
            return;
        }
        self.closing_overlays.retain(|o| o.id != id);
        self.open_overlays.retain(|o| o.id != id);

        let enter_duration = self.config.animations.overlay_enter_duration;
        let (enter_generation, enter_task) =
            if self.animations_active(cx) && !enter_duration.is_zero() {
                let generation = self.next_anim_gen();
                let target_id = id.clone();
                let task = cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(enter_duration).await;
                    let _ = this.update(cx, |this, cx| {
                        if let Some(overlay) =
                            this.open_overlays.iter_mut().find(|o| o.id == target_id)
                            && overlay.enter_generation == Some(generation)
                        {
                            overlay.enter_generation = None;
                            overlay._enter_task = None;
                            cx.notify();
                        }
                    });
                });
                (Some(generation), Some(task))
            } else {
                (None, None)
            };

        self.open_overlays.push(ActiveOverlay {
            id: id.clone(),
            anchor,
            placement,
            enter_generation,
            enter_duration,
            _enter_task: enter_task,
        });
        cx.emit(IslandLayoutEvent::OverlayOpened { overlay_id: id });
        cx.notify();
    }

    fn begin_overlay_exit(&mut self, removed: ActiveOverlay, cx: &mut Context<Self>) {
        let duration = self.config.animations.overlay_exit_duration;
        if !self.animations_active(cx)
            || duration.is_zero()
            || self.registry.find_overlay(removed.id.as_ref()).is_none()
        {
            return;
        }
        self.closing_overlays.retain(|o| o.id != removed.id);
        let generation = self.next_anim_gen();
        let target_id = removed.id.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                let before = this.closing_overlays.len();
                this.closing_overlays
                    .retain(|o| !(o.id == target_id && o.generation == generation));
                if this.closing_overlays.len() != before {
                    cx.notify();
                }
            });
        });
        self.closing_overlays.push(ClosingOverlay {
            id: removed.id,
            anchor: removed.anchor,
            placement: removed.placement,
            generation,
            duration,
            _task: task,
        });
    }

    pub fn close_overlay(&mut self, overlay_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(pos) = self
            .open_overlays
            .iter()
            .position(|o| o.id.as_ref() == overlay_id)
        else {
            return false;
        };
        let removed = self.open_overlays.remove(pos);
        let closed_id = removed.id.clone();
        self.begin_overlay_exit(removed, cx);
        cx.emit(IslandLayoutEvent::OverlayClosed {
            overlay_id: closed_id,
        });
        cx.notify();
        true
    }

    pub fn toggle_overlay(
        &mut self,
        overlay_id: impl Into<SharedString>,
        anchor: Option<Point<Pixels>>,
        placement: Option<OverlayPlacement>,
        cx: &mut Context<Self>,
    ) {
        let id = overlay_id.into();
        if self.is_overlay_open(id.as_ref()) {
            self.close_overlay(id.as_ref(), cx);
        } else {
            self.open_overlay(id, anchor, placement, cx);
        }
    }

    pub fn close_top_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(top) = self.open_overlays.pop() else {
            return false;
        };
        let closed_id = top.id.clone();
        self.begin_overlay_exit(top, cx);
        cx.emit(IslandLayoutEvent::OverlayClosed {
            overlay_id: closed_id,
        });
        cx.notify();
        true
    }

    pub fn close_top_dismissible_overlay(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(top) = self.open_overlays.last() else {
            return false;
        };
        let dismissible = self
            .registry
            .find_overlay(top.id.as_ref())
            .is_some_and(|panel| panel.dismiss_on_escape);
        if !dismissible {
            return false;
        }
        self.close_top_overlay(cx)
    }

    pub fn close_all_overlays(&mut self, cx: &mut Context<Self>) {
        if self.open_overlays.is_empty() {
            return;
        }
        let closed: Vec<ActiveOverlay> = std::mem::take(&mut self.open_overlays);
        for overlay in closed.into_iter().rev() {
            let closed_id = overlay.id.clone();
            self.begin_overlay_exit(overlay, cx);
            cx.emit(IslandLayoutEvent::OverlayClosed {
                overlay_id: closed_id,
            });
        }
        cx.notify();
    }

    pub fn register_command(
        &mut self,
        command: LayoutCommand,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        for shortcut in &command.shortcuts {
            shortcut.validate()?;
        }
        let id = command.id.clone();
        let new_shortcuts = command.shortcuts.clone();
        let old_shortcuts = self.registry.upsert_command(command);
        if !old_shortcuts.is_empty() {
            unbind_command_shortcuts(&old_shortcuts, cx);
        }
        bind_command_shortcuts(&id, &new_shortcuts, cx)?;
        cx.notify();
        Ok(())
    }

    pub fn unregister_command(&mut self, command_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(removed) = self.registry.remove_command(command_id) else {
            return false;
        };
        if !removed.shortcuts.is_empty() {
            unbind_command_shortcuts(&removed.shortcuts, cx);
        }
        cx.notify();
        true
    }

    pub fn rebind_command_shortcuts(
        &mut self,
        command_id: &str,
        shortcuts: Vec<Shortcut>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        for shortcut in &shortcuts {
            shortcut.validate()?;
        }
        let (id, old_shortcuts) = {
            let Some(cmd) = self.registry.find_command_mut(command_id) else {
                return Err(format!("command `{command_id}` is not registered"));
            };
            let prev = std::mem::replace(&mut cmd.shortcuts, shortcuts.clone());
            (cmd.id.clone(), prev)
        };
        if !old_shortcuts.is_empty() {
            unbind_command_shortcuts(&old_shortcuts, cx);
        }
        bind_command_shortcuts(&id, &shortcuts, cx)?;
        cx.notify();
        Ok(())
    }

    pub fn unbind_command_shortcuts(&mut self, command_id: &str, cx: &mut Context<Self>) -> bool {
        let old_shortcuts = match self.registry.find_command_mut(command_id) {
            Some(cmd) => std::mem::take(&mut cmd.shortcuts),
            None => return false,
        };
        if old_shortcuts.is_empty() {
            return false;
        }
        unbind_command_shortcuts(&old_shortcuts, cx);
        cx.notify();
        true
    }

    pub fn commands(&self) -> Vec<&LayoutCommand> {
        self.registry.commands().iter().map(|e| &e.item).collect()
    }

    pub fn find_command(&self, command_id: &str) -> Option<&LayoutCommand> {
        self.registry.find_command(command_id)
    }

    pub fn command_items(&self, cx: &App) -> Vec<CommandItem> {
        self.registry
            .commands()
            .iter()
            .map(|e| e.item.to_command_item(cx))
            .collect()
    }

    pub fn execute_command(
        &mut self,
        command_id: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command_id = command_id.into();
        let Some(exec) = self.prepare_command_execution(command_id.as_ref(), cx) else {
            return false;
        };
        window.defer(cx, move |window, cx| {
            exec.run(window, cx);
        });
        true
    }

    fn prepare_command_execution(
        &mut self,
        command_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<PreparedCommandExecution> {
        let (handler, id) = {
            let cmd = self.registry.find_command(command_id)?;
            if !cmd.is_enabled(cx) {
                return None;
            }
            (cmd.handler.clone()?, cmd.id.clone())
        };
        cx.emit(IslandLayoutEvent::CommandExecuted { command_id: id });
        Some(PreparedCommandExecution {
            handler,
            actions: self.actions.clone(),
        })
    }

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.config.enable_command_palette {
            return;
        }
        let items = self.command_items(cx);
        let theme = crate::theme::resolve_theme(self.config.theme, cx);
        let palette = match &self.command_palette {
            Some(existing) => existing.clone(),
            None => {
                let placeholder = self.config.command_palette_placeholder.clone();
                let created = cx.new(|cx| {
                    CommandPalette::with_placeholder(items.clone(), placeholder, cx)
                });
                let sub = cx.subscribe_in(
                    &created,
                    window,
                    |this, _, event: &CommandPaletteEvent, window, cx| match event {
                        CommandPaletteEvent::Executed(id) => {
                            this.palette_open = false;
                            if let Some(exec) = this.prepare_command_execution(id.as_ref(), cx) {
                                window.defer(cx, move |window, cx| {
                                    exec.run(window, cx);
                                });
                            }
                            cx.notify();
                        }
                        CommandPaletteEvent::Dismissed => {
                            this.palette_open = false;
                            cx.notify();
                        }
                        CommandPaletteEvent::SearchChanged { .. } => {}
                    },
                );
                self._subscriptions.push(sub);
                self.command_palette = Some(created.clone());
                created
            }
        };
        palette.update(cx, |p, cx| {
            p.set_theme(theme, cx);
            p.set_items(items, cx);
            p.open(window, cx);
        });
        self.palette_open = true;
        cx.notify();
    }

    pub fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = &self.command_palette {
            palette.update(cx, |p, cx| p.close(window, cx));
        }
        if self.palette_open {
            self.palette_open = false;
            cx.notify();
        }
    }

    pub fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_command_palette_open(cx) {
            self.close_command_palette(window, cx);
        } else {
            self.open_command_palette(window, cx);
        }
    }

    pub fn is_command_palette_open(&self, cx: &App) -> bool {
        self.command_palette
            .as_ref()
            .is_some_and(|p| p.read(cx).is_open())
    }

    pub fn has_active_overlay(&self) -> bool {
        !self.open_overlays.is_empty() || self.palette_open
    }

    pub fn is_overlay_open(&self, overlay_id: &str) -> bool {
        self.open_overlays
            .iter()
            .any(|o| o.id.as_ref() == overlay_id)
    }

    pub fn active_overlay_ids(&self) -> Vec<&str> {
        self.open_overlays.iter().map(|o| o.id.as_ref()).collect()
    }

    pub fn unregister_panel(&mut self, panel_id: &str, cx: &mut Context<Self>) -> bool {
        let Some(slot) = self.registry.remove_panel(panel_id) else {
            return false;
        };
        let next_active = self
            .registry
            .panels_for(slot)
            .first()
            .map(|e| e.descriptor.id.clone());
        let active_slot = self.active_id_mut(slot);
        if active_slot.as_deref() == Some(panel_id) {
            *active_slot = next_active.clone();
        }
        if next_active.is_none() && slot.is_dock() {
            self.set_visible_raw(slot, false);
            self.dock_transitions[slot_index(slot)] = None;
        }
        cx.emit(IslandLayoutEvent::PanelClosed {
            slot,
            panel_id: SharedString::from(panel_id.to_owned()),
        });
        cx.notify();
        true
    }

    pub fn active_panel_id(&self, slot: PanelSlot) -> Option<&SharedString> {
        match slot {
            PanelSlot::MainLeft => self.active_left.as_ref(),
            PanelSlot::MainCenter => self.active_center.as_ref(),
            PanelSlot::MainBottom => self.active_bottom.as_ref(),
            PanelSlot::MainRight => self.active_right.as_ref(),
        }
    }

    pub fn activate_panel(&mut self, panel_id: impl Into<SharedString>, cx: &mut Context<Self>) {
        let panel_id = panel_id.into();
        let Some(slot) = self.registry.find_panel_slot(panel_id.as_ref()) else {
            return;
        };
        let prev_active = self.active_panel_id(slot).cloned();
        let was_visible = self.is_slot_visible(slot);
        *self.active_id_mut(slot) = Some(panel_id.clone());
        if slot.is_dock() {
            self.set_visible_raw(slot, true);
            self.mark_visibility_explicit(slot);
            if !was_visible {
                self.start_dock_transition(slot, DockTransitionKind::Opening, cx);
            }
        }
        if prev_active.is_some() && prev_active.as_ref() != Some(&panel_id) {
            self.start_switch_transition(slot, cx);
        }
        cx.emit(IslandLayoutEvent::PanelActivated { slot, panel_id });
        cx.notify();
    }

    pub fn close_panel(&mut self, panel_id: &str, cx: &mut Context<Self>) {
        let Some(slot) = self.registry.find_panel_slot(panel_id) else {
            return;
        };
        let closable = self
            .registry
            .panels_for(slot)
            .iter()
            .find(|e| e.descriptor.id.as_ref() == panel_id)
            .is_some_and(|e| e.descriptor.closable);
        if closable {
            self.unregister_panel(panel_id, cx);
        } else if slot.is_dock() {
            self.set_slot_visible(slot, false, cx);
        }
    }

    pub fn is_slot_visible(&self, slot: PanelSlot) -> bool {
        match slot {
            PanelSlot::MainCenter => true,
            PanelSlot::MainLeft => self.left_visible && !self.registry.panels_for(slot).is_empty(),
            PanelSlot::MainBottom => {
                self.bottom_visible && !self.registry.panels_for(slot).is_empty()
            }
            PanelSlot::MainRight => self.right_visible && !self.registry.panels_for(slot).is_empty(),
        }
    }

    pub fn toggle_slot(&mut self, slot: PanelSlot, cx: &mut Context<Self>) {
        if !slot.is_dock() {
            return;
        }
        let next = !self.raw_visible(slot);
        self.set_slot_visible(slot, next, cx);
    }

    pub fn set_slot_visible(&mut self, slot: PanelSlot, visible: bool, cx: &mut Context<Self>) {
        if !slot.is_dock() {
            return;
        }
        self.mark_visibility_explicit(slot);
        if self.raw_visible(slot) != visible {
            self.set_visible_raw(slot, visible);
            if !self.registry.panels_for(slot).is_empty() {
                let kind = if visible {
                    DockTransitionKind::Opening
                } else {
                    DockTransitionKind::Closing
                };
                self.start_dock_transition(slot, kind, cx);
            }
            cx.emit(IslandLayoutEvent::SlotVisibilityChanged { slot, visible });
            cx.notify();
        }
    }

    pub fn set_slot_size(&mut self, slot: PanelSlot, size: f32, cx: &mut Context<Self>) {
        if !slot.is_dock() || !size.is_finite() {
            return;
        }
        let clamped = self.clamp_slot_size(slot, size);
        let changed = match slot {
            PanelSlot::MainLeft => {
                let c = (self.left_width - clamped).abs() > f32::EPSILON;
                self.left_width = clamped;
                c
            }
            PanelSlot::MainRight => {
                let c = (self.right_width - clamped).abs() > f32::EPSILON;
                self.right_width = clamped;
                c
            }
            PanelSlot::MainBottom => {
                let c = (self.bottom_height - clamped).abs() > f32::EPSILON;
                self.bottom_height = clamped;
                c
            }
            PanelSlot::MainCenter => false,
        };
        if changed {
            cx.emit(IslandLayoutEvent::PanelResized {
                slot,
                size: clamped,
            });
            cx.notify();
        }
    }

    pub fn reset_slot_size(&mut self, slot: PanelSlot, cx: &mut Context<Self>) {
        let default_size = match slot {
            PanelSlot::MainLeft => self.config.left_default_width,
            PanelSlot::MainRight => self.config.right_default_width,
            PanelSlot::MainBottom => self.config.bottom_default_height,
            PanelSlot::MainCenter => return,
        };
        self.set_slot_size(slot, default_size, cx);
    }

    pub fn reset_sizes(&mut self, cx: &mut Context<Self>) {
        self.set_slot_size(PanelSlot::MainLeft, self.config.left_default_width, cx);
        self.set_slot_size(PanelSlot::MainRight, self.config.right_default_width, cx);
        self.set_slot_size(PanelSlot::MainBottom, self.config.bottom_default_height, cx);
    }

    pub fn select_sidebar_item(
        &mut self,
        item_id: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((dispatcher, action)) = self.prepare_sidebar_selection(item_id.into(), cx) {
            window.defer(cx, move |window, cx| {
                dispatcher.dispatch_boxed(action.as_ref(), window, cx);
            });
        }
    }

    pub(super) fn prepare_sidebar_selection(
        &mut self,
        item_id: SharedString,
        cx: &mut Context<Self>,
    ) -> Option<(ActionDispatcher, Box<dyn gpui::Action>)> {
        let (custom_action, target_panel, toggle_slot) = match self
            .registry
            .find_sidebar_item(item_id.as_ref())
        {
            Some(item) => (
                item.on_select_action.clone(),
                item.target_panel.clone(),
                item.toggle_slot,
            ),
            None => return None,
        };
        let keeps_selection = custom_action.is_some() || target_panel.is_some();
        if keeps_selection {
            self.selected_sidebar_id = Some(item_id.clone());
        }
        cx.emit(IslandLayoutEvent::SidebarItemSelected {
            item_id: item_id.clone(),
        });
        let pending = if let Some(make_action) = custom_action {
            Some((self.actions.clone(), make_action()))
        } else {
            if let Some(panel_id) = target_panel {
                self.activate_panel(panel_id, cx);
            } else if let Some(slot) = toggle_slot {
                self.toggle_slot(slot, cx);
            }
            None
        };
        cx.notify();
        pending
    }

    pub(super) fn prepare_sidebar_alt_action(
        &self,
        item_id: &str,
    ) -> Option<(ActionDispatcher, Box<dyn gpui::Action>)> {
        let alt_fn = self
            .registry
            .find_sidebar_item(item_id)
            .and_then(|item| item.on_alt_action.clone())?;
        Some((self.actions.clone(), alt_fn()))
    }

    pub fn effective_left_width(&self) -> f32 {
        self.clamp_slot_size(PanelSlot::MainLeft, self.left_width)
    }

    pub fn effective_right_width(&self) -> f32 {
        self.clamp_slot_size(PanelSlot::MainRight, self.right_width)
    }

    pub fn effective_bottom_height(&self) -> f32 {
        self.clamp_slot_size(PanelSlot::MainBottom, self.bottom_height)
    }

    pub fn snapshot_state(&self) -> IslandLayoutSnapshot {
        IslandLayoutSnapshot {
            left_width: self.left_width,
            right_width: self.right_width,
            bottom_height: self.bottom_height,
            left_visible: self.left_visible,
            right_visible: self.right_visible,
            bottom_visible: self.bottom_visible,
            active_left: self.active_left.as_ref().map(|s| s.to_string()),
            active_center: self.active_center.as_ref().map(|s| s.to_string()),
            active_bottom: self.active_bottom.as_ref().map(|s| s.to_string()),
            active_right: self.active_right.as_ref().map(|s| s.to_string()),
            selected_sidebar_id: self.selected_sidebar_id.as_ref().map(|s| s.to_string()),
        }
    }

    pub fn restore_state(&mut self, snapshot: &IslandLayoutSnapshot, cx: &mut Context<Self>) {
        if snapshot.left_width.is_finite() {
            self.left_width = snapshot
                .left_width
                .clamp(self.config.left_min_width, self.config.left_max_width);
        }
        if snapshot.right_width.is_finite() {
            self.right_width = snapshot
                .right_width
                .clamp(self.config.right_min_width, self.config.right_max_width);
        }
        if snapshot.bottom_height.is_finite() {
            self.bottom_height = snapshot
                .bottom_height
                .clamp(self.config.bottom_min_height, self.config.bottom_max_height);
        }
        self.left_visible = snapshot.left_visible;
        self.right_visible = snapshot.right_visible;
        self.bottom_visible = snapshot.bottom_visible;
        self.left_visible_explicit = true;
        self.right_visible_explicit = true;
        self.bottom_visible_explicit = true;

        if let Some(id) = &snapshot.active_left
            && self.registry.find_panel_slot(id) == Some(PanelSlot::MainLeft)
        {
            self.active_left = Some(id.clone().into());
        }
        if let Some(id) = &snapshot.active_center
            && self.registry.find_panel_slot(id) == Some(PanelSlot::MainCenter)
        {
            self.active_center = Some(id.clone().into());
        }
        if let Some(id) = &snapshot.active_bottom
            && self.registry.find_panel_slot(id) == Some(PanelSlot::MainBottom)
        {
            self.active_bottom = Some(id.clone().into());
        }
        if let Some(id) = &snapshot.active_right
            && self.registry.find_panel_slot(id) == Some(PanelSlot::MainRight)
        {
            self.active_right = Some(id.clone().into());
        }
        self.selected_sidebar_id = snapshot.selected_sidebar_id.clone().map(Into::into);
        cx.notify();
    }

    pub(super) fn start_resize(&mut self, slot: PanelSlot, position: Point<Pixels>) {
        if slot.is_dock() {
            self.dock_transitions[slot_index(slot)] = None;
        }
        let (start_pos, start_size) = match slot {
            PanelSlot::MainLeft => (f32::from(position.x), self.effective_left_width()),
            PanelSlot::MainRight => (f32::from(position.x), self.effective_right_width()),
            PanelSlot::MainBottom => (f32::from(position.y), self.effective_bottom_height()),
            PanelSlot::MainCenter => return,
        };
        self.active_resize = Some(ActiveResize {
            slot,
            start_pos,
            start_size,
        });
    }

    pub(super) fn apply_resize_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(resize) = self.active_resize else {
            return;
        };
        let next_size = match resize.slot {
            PanelSlot::MainLeft => resize.start_size + (f32::from(position.x) - resize.start_pos),
            PanelSlot::MainRight => resize.start_size - (f32::from(position.x) - resize.start_pos),
            PanelSlot::MainBottom => resize.start_size - (f32::from(position.y) - resize.start_pos),
            PanelSlot::MainCenter => return,
        };
        self.set_slot_size(resize.slot, next_size, cx);
    }

    pub(super) fn end_resize(&mut self, cx: &mut Context<Self>) {
        let Some(resize) = self.active_resize.take() else {
            return;
        };
        let final_size = match resize.slot {
            PanelSlot::MainLeft => self.effective_left_width(),
            PanelSlot::MainRight => self.effective_right_width(),
            PanelSlot::MainBottom => self.effective_bottom_height(),
            PanelSlot::MainCenter => return,
        };
        cx.emit(IslandLayoutEvent::PanelResizeEnded {
            slot: resize.slot,
            size: final_size,
        });
    }

    pub(super) fn clamp_slot_size(&self, slot: PanelSlot, raw: f32) -> f32 {
        let (ws_w, ws_h) = self.workspace_bounds.get();
        match slot {
            PanelSlot::MainLeft => {
                let mut max_w = self.config.left_max_width;
                if ws_w > 0.0 {
                    let other_w = if self.is_slot_visible(PanelSlot::MainRight) {
                        self.right_width
                            .clamp(self.config.right_min_width, self.config.right_max_width)
                    } else {
                        0.0
                    };
                    let dynamic_max = (ws_w - other_w - self.config.center_min_width - 16.0)
                        .max(self.config.left_min_width);
                    max_w = max_w.min(dynamic_max);
                }
                raw.clamp(self.config.left_min_width, max_w.max(self.config.left_min_width))
            }
            PanelSlot::MainRight => {
                let mut max_w = self.config.right_max_width;
                if ws_w > 0.0 {
                    let other_w = if self.is_slot_visible(PanelSlot::MainLeft) {
                        self.left_width
                            .clamp(self.config.left_min_width, self.config.left_max_width)
                    } else {
                        0.0
                    };
                    let dynamic_max = (ws_w - other_w - self.config.center_min_width - 16.0)
                        .max(self.config.right_min_width);
                    max_w = max_w.min(dynamic_max);
                }
                raw.clamp(
                    self.config.right_min_width,
                    max_w.max(self.config.right_min_width),
                )
            }
            PanelSlot::MainBottom => {
                let mut max_h = self.config.bottom_max_height;
                if ws_h > 0.0 {
                    let dynamic_max = (ws_h - self.config.center_min_height - 12.0)
                        .max(self.config.bottom_min_height);
                    max_h = max_h.min(dynamic_max);
                }
                raw.clamp(
                    self.config.bottom_min_height,
                    max_h.max(self.config.bottom_min_height),
                )
            }
            PanelSlot::MainCenter => raw,
        }
    }

    fn apply_panel_registered(&mut self, slot: PanelSlot, id: SharedString, default_open: bool) {
        let active_slot = self.active_id_mut(slot);
        if active_slot.is_none() {
            *active_slot = Some(id);
        }
        if slot.is_dock() && !self.is_visibility_explicit(slot) && default_open {
            self.set_visible_raw(slot, true);
        }
    }

    fn active_id_mut(&mut self, slot: PanelSlot) -> &mut Option<SharedString> {
        match slot {
            PanelSlot::MainLeft => &mut self.active_left,
            PanelSlot::MainCenter => &mut self.active_center,
            PanelSlot::MainBottom => &mut self.active_bottom,
            PanelSlot::MainRight => &mut self.active_right,
        }
    }

    fn raw_visible(&self, slot: PanelSlot) -> bool {
        match slot {
            PanelSlot::MainCenter => true,
            PanelSlot::MainLeft => self.left_visible,
            PanelSlot::MainBottom => self.bottom_visible,
            PanelSlot::MainRight => self.right_visible,
        }
    }

    fn set_visible_raw(&mut self, slot: PanelSlot, visible: bool) {
        match slot {
            PanelSlot::MainCenter => {}
            PanelSlot::MainLeft => self.left_visible = visible,
            PanelSlot::MainBottom => self.bottom_visible = visible,
            PanelSlot::MainRight => self.right_visible = visible,
        }
    }

    fn is_visibility_explicit(&self, slot: PanelSlot) -> bool {
        match slot {
            PanelSlot::MainCenter => true,
            PanelSlot::MainLeft => self.left_visible_explicit,
            PanelSlot::MainBottom => self.bottom_visible_explicit,
            PanelSlot::MainRight => self.right_visible_explicit,
        }
    }

    fn mark_visibility_explicit(&mut self, slot: PanelSlot) {
        match slot {
            PanelSlot::MainCenter => {}
            PanelSlot::MainLeft => self.left_visible_explicit = true,
            PanelSlot::MainBottom => self.bottom_visible_explicit = true,
            PanelSlot::MainRight => self.right_visible_explicit = true,
        }
    }
}
