//! Built-in layout actions and cross-panel [`ActionDispatcher`] for [`super::IslandLayout`].

use gpui::{App, Context, Div, Entity, InteractiveElement, Pixels, Point, SharedString, Stateful, Window};
use std::any::TypeId;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Dock slot inside an [`super::IslandLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PanelSlot {
    MainLeft,
    MainCenter,
    MainBottom,
    MainRight,
}

impl PanelSlot {
    pub const ALL: [Self; 4] = [
        Self::MainLeft,
        Self::MainCenter,
        Self::MainBottom,
        Self::MainRight,
    ];

    pub fn is_dock(self) -> bool {
        self != Self::MainCenter
    }
}

/// Activates a registered panel by ID and ensures its dock slot is visible.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ActivatePanel {
    pub panel_id: SharedString,
}

/// Closes a closable panel by ID (or hides its dock slot if it was the only panel).
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ClosePanel {
    pub panel_id: SharedString,
}

/// Toggles visibility of a dock slot (`MainLeft`, `MainBottom`, or `MainRight`).
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct TogglePanelSlot {
    pub slot: PanelSlot,
}

/// Explicitly sets visibility of a dock slot.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct SetPanelSlotVisible {
    pub slot: PanelSlot,
    pub visible: bool,
}

/// Resizes a dock slot (width for left/right, height for bottom), clamped to configured limits.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ResizePanelSlot {
    pub slot: PanelSlot,
    pub size: f32,
}

/// Resets all dock slot widths and heights to their configured defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ResetLayoutSizes;

/// Selects an icon sidebar entry by ID and executes its bound action or target panel activation.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct SelectSidebarItem {
    pub item_id: SharedString,
}

/// Preferred anchor alignment for floating popover overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum OverlayPlacement {
    BelowLeft,
    BelowRight,
    AboveLeft,
    AboveRight,
    RightTop,
    RightBottom,
}

/// Opens a registered floating overlay (`Modal`, `Popover`, or `Drawer`).
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct OpenOverlay {
    pub overlay_id: SharedString,
    pub anchor: Option<Point<Pixels>>,
    pub placement: Option<OverlayPlacement>,
}

impl OpenOverlay {
    pub fn new(overlay_id: impl Into<SharedString>) -> Self {
        Self {
            overlay_id: overlay_id.into(),
            anchor: None,
            placement: None,
        }
    }

    pub fn modal(overlay_id: impl Into<SharedString>) -> Self {
        Self::new(overlay_id)
    }

    pub fn anchored(overlay_id: impl Into<SharedString>, anchor: Point<Pixels>) -> Self {
        Self {
            overlay_id: overlay_id.into(),
            anchor: Some(anchor),
            placement: None,
        }
    }

    pub fn with_placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = Some(placement);
        self
    }
}

/// Closes a registered floating overlay by ID.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct CloseOverlay {
    pub overlay_id: SharedString,
}

impl CloseOverlay {
    pub fn new(overlay_id: impl Into<SharedString>) -> Self {
        Self {
            overlay_id: overlay_id.into(),
        }
    }
}

/// Toggles a registered floating overlay open or closed.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ToggleOverlay {
    pub overlay_id: SharedString,
    pub anchor: Option<Point<Pixels>>,
    pub placement: Option<OverlayPlacement>,
}

impl ToggleOverlay {
    pub fn new(overlay_id: impl Into<SharedString>) -> Self {
        Self {
            overlay_id: overlay_id.into(),
            anchor: None,
            placement: None,
        }
    }

    pub fn modal(overlay_id: impl Into<SharedString>) -> Self {
        Self::new(overlay_id)
    }

    pub fn anchored(overlay_id: impl Into<SharedString>, anchor: Point<Pixels>) -> Self {
        Self {
            overlay_id: overlay_id.into(),
            anchor: Some(anchor),
            placement: None,
        }
    }

    pub fn with_placement(mut self, placement: OverlayPlacement) -> Self {
        self.placement = Some(placement);
        self
    }
}

/// Closes the topmost open floating overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct CloseTopOverlay;

/// Enables or disables layout panel and overlay animations at runtime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct SetAnimationsEnabled {
    pub enabled: bool,
}

/// Executes a registered layout command by ID.
#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct RunCommand {
    pub command_id: SharedString,
}

impl RunCommand {
    pub fn new(command_id: impl Into<SharedString>) -> Self {
        Self {
            command_id: command_id.into(),
        }
    }
}

/// Opens the built-in command palette overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct OpenCommandPalette;

/// Closes the built-in command palette overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct CloseCommandPalette;

/// Toggles the built-in command palette overlay open or closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, gpui::Action)]
#[action(namespace = island_layout, no_json)]
pub struct ToggleCommandPalette;

type ErasedActionHandler = Rc<dyn Fn(&dyn gpui::Action, &mut Window, &mut App)>;
type ElementActionBinder = Rc<dyn Fn(Stateful<Div>, ActionDispatcher) -> Stateful<Div>>;

#[derive(Default)]
struct ActionBusState {
    handlers: HashMap<TypeId, Vec<ErasedActionHandler>>,
    binders: HashMap<TypeId, ElementActionBinder>,
}

/// Focus-independent cross-panel action dispatcher owned by an [`super::IslandLayout`].
///
/// Handlers registered via [`Self::on_action`] or [`Self::on_entity_action`] are invoked
/// both when an action is dispatched directly through [`Self::dispatch`] and when a native
/// GPUI action bubbles through the layout root via `window.dispatch_action` or keybindings.
#[derive(Clone, Default)]
pub struct ActionDispatcher {
    state: Rc<RefCell<ActionBusState>>,
}

impl ActionDispatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a handler for action type `A`.
    ///
    /// Also registers an element-level `.on_action::<A>` binder so native GPUI actions
    /// dispatched within the focused [`super::IslandLayout`] tree route here automatically.
    pub fn on_action<A: gpui::Action>(
        &self,
        handler: impl Fn(&A, &mut Window, &mut App) + 'static,
    ) {
        let type_id = TypeId::of::<A>();
        let erased: ErasedActionHandler = Rc::new(move |action, window, cx| {
            if let Some(typed) = action.as_any().downcast_ref::<A>() {
                handler(typed, window, cx);
            }
        });
        let mut state = self.state.borrow_mut();
        state.handlers.entry(type_id).or_default().push(erased);
        state.binders.entry(type_id).or_insert_with(|| {
            Rc::new(|el: Stateful<Div>, dispatcher: ActionDispatcher| {
                el.on_action(move |action: &A, window, cx| {
                    dispatcher.dispatch_boxed(action, window, cx);
                })
            })
        });
    }

    /// Registers an entity-scoped handler using a [`gpui::WeakEntity`] so dropped views
    /// are automatically ignored without leaking references.
    pub fn on_entity_action<V: 'static, A: gpui::Action>(
        &self,
        entity: &Entity<V>,
        handler: impl Fn(&mut V, &A, &mut Window, &mut Context<V>) + 'static,
    ) {
        let weak = entity.downgrade();
        self.on_action::<A>(move |action, window, cx| {
            let _ = weak.update(cx, |view, cx| {
                handler(view, action, window, cx);
            });
        });
    }

    /// Dispatches a typed action to all matching handlers. Returns `true` if at least
    /// one handler was registered for `A`.
    pub fn dispatch<A: gpui::Action>(
        &self,
        action: A,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.dispatch_boxed(&action, window, cx)
    }

    /// Dispatches a type-erased GPUI action to all matching handlers.
    ///
    /// Clones the matching handler slice and drops the internal `RefCell` borrow before
    /// invoking any handler so chained/recursive dispatches are borrow-safe.
    pub fn dispatch_boxed(
        &self,
        action: &dyn gpui::Action,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let type_id = action.as_any().type_id();
        let handlers: Vec<ErasedActionHandler> = {
            let state = self.state.borrow();
            match state.handlers.get(&type_id) {
                Some(list) if !list.is_empty() => list.clone(),
                _ => return false,
            }
        };
        for handler in handlers {
            handler(action, window, cx);
        }
        true
    }

    /// Attaches one `.on_action::<A>` listener per registered action type onto `element`.
    pub(super) fn bind_to_element(&self, mut element: Stateful<Div>) -> Stateful<Div> {
        let binders: Vec<ElementActionBinder> = self
            .state
            .borrow()
            .binders
            .values()
            .cloned()
            .collect();
        for binder in binders {
            element = binder(element, self.clone());
        }
        element
    }
}
