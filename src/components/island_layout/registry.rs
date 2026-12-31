//! View, panel, topbar, statusbar, and icon-sidebar registration types for [`super::IslandLayout`].

use super::actions::{ActionDispatcher, OverlayPlacement, PanelSlot};
use super::commands::{LayoutCommand, Shortcut};
use super::services::ServiceRegistry;
use crate::components::Icon;
use crate::theme::ThemePreset;
use gpui::{AnyElement, AnyView, App, Context, Entity, IntoElement, SharedString, Window};
use std::collections::BTreeMap;
use std::rc::Rc;

/// Metadata and content view for a panel registered into one of the four main slots.
pub struct PanelDescriptor {
    pub id: SharedString,
    pub title: SharedString,
    pub icon: Option<Icon>,
    pub order: i32,
    pub badge: Option<SharedString>,
    pub show_header: bool,
    pub closable: bool,
    pub default_open: bool,
    pub view: AnyView,
}

impl PanelDescriptor {
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        view: impl Into<AnyView>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            order: 0,
            badge: None,
            show_header: true,
            closable: false,
            default_open: true,
            view: view.into(),
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn show_header(mut self, show: bool) -> Self {
        self.show_header = show;
        self
    }

    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }
}

macro_rules! define_typed_panel {
    ($name:ident, $doc:literal, $default_header:expr) => {
        #[doc = $doc]
        pub struct $name(pub PanelDescriptor);

        impl $name {
            pub fn new(
                id: impl Into<SharedString>,
                title: impl Into<SharedString>,
                view: impl Into<AnyView>,
            ) -> Self {
                Self(PanelDescriptor::new(id, title, view).show_header($default_header))
            }

            pub fn icon(mut self, icon: Icon) -> Self {
                self.0 = self.0.icon(icon);
                self
            }

            pub fn order(mut self, order: i32) -> Self {
                self.0 = self.0.order(order);
                self
            }

            pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
                self.0 = self.0.badge(badge);
                self
            }

            pub fn show_header(mut self, show: bool) -> Self {
                self.0 = self.0.show_header(show);
                self
            }

            pub fn closable(mut self, closable: bool) -> Self {
                self.0 = self.0.closable(closable);
                self
            }

            pub fn default_open(mut self, open: bool) -> Self {
                self.0 = self.0.default_open(open);
                self
            }

            pub fn into_descriptor(self) -> PanelDescriptor {
                self.0
            }
        }
    };
}

define_typed_panel!(
    MainLeftPanel,
    "Typed descriptor for a panel docked in [`PanelSlot::MainLeft`].",
    true
);
define_typed_panel!(
    MainCenterPanel,
    "Typed descriptor for a panel mounted in [`PanelSlot::MainCenter`].",
    false
);
define_typed_panel!(
    MainBottomPanel,
    "Typed descriptor for a panel docked in [`PanelSlot::MainBottom`].",
    true
);
define_typed_panel!(
    MainRightPanel,
    "Typed descriptor for a panel docked in [`PanelSlot::MainRight`].",
    true
);

/// Renderable content for chrome slots (TopBar and StatusBar).
#[derive(Clone)]
pub enum SlotContent {
    View(AnyView),
    Builder(Rc<dyn Fn(ThemePreset, &mut Window, &mut App) -> AnyElement>),
}

impl SlotContent {
    pub fn render(
        &self,
        theme: ThemePreset,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        match self {
            Self::View(view) => view.clone().into_any_element(),
            Self::Builder(builder) => builder(theme, window, cx),
        }
    }
}

/// Horizontal region within the TopBar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TopBarAlign {
    Left,
    Center,
    Right,
}

/// Registered TopBar contribution.
#[derive(Clone)]
pub struct TopBarItem {
    pub id: SharedString,
    pub align: TopBarAlign,
    pub order: i32,
    pub content: SlotContent,
}

impl TopBarItem {
    pub fn view(
        id: impl Into<SharedString>,
        align: TopBarAlign,
        view: impl Into<AnyView>,
    ) -> Self {
        Self {
            id: id.into(),
            align,
            order: 0,
            content: SlotContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        align: TopBarAlign,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            align,
            order: 0,
            content: SlotContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }
}

/// Horizontal region within the StatusBar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StatusBarAlign {
    Left,
    Right,
}

/// Registered StatusBar contribution.
#[derive(Clone)]
pub struct StatusBarItem {
    pub id: SharedString,
    pub align: StatusBarAlign,
    pub order: i32,
    pub content: SlotContent,
}

impl StatusBarItem {
    pub fn view(
        id: impl Into<SharedString>,
        align: StatusBarAlign,
        view: impl Into<AnyView>,
    ) -> Self {
        Self {
            id: id.into(),
            align,
            order: 0,
            content: SlotContent::View(view.into()),
        }
    }

    pub fn custom(
        id: impl Into<SharedString>,
        align: StatusBarAlign,
        render_fn: impl Fn(ThemePreset, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            align,
            order: 0,
            content: SlotContent::Builder(Rc::new(render_fn)),
        }
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }
}

/// Visual section inside the leftmost IconSidebar.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconSidebarGroup {
    Main { id: SharedString, order: i32 },
    Footer,
}

impl IconSidebarGroup {
    pub fn primary() -> Self {
        Self::Main {
            id: "primary".into(),
            order: 0,
        }
    }

    pub fn secondary() -> Self {
        Self::Main {
            id: "secondary".into(),
            order: 10,
        }
    }

    pub fn tools() -> Self {
        Self::Main {
            id: "tools".into(),
            order: 20,
        }
    }

    pub fn group(id: impl Into<SharedString>, order: i32) -> Self {
        Self::Main {
            id: id.into(),
            order,
        }
    }

    pub fn footer() -> Self {
        Self::Footer
    }
}

impl Default for IconSidebarGroup {
    fn default() -> Self {
        Self::primary()
    }
}

/// Registered entry in the leftmost IconSidebar.
#[derive(Clone)]
pub struct IconSidebarItem {
    pub id: SharedString,
    pub label: SharedString,
    pub icon: Icon,
    pub group: IconSidebarGroup,
    pub order: i32,
    pub target_panel: Option<SharedString>,
    pub toggle_slot: Option<PanelSlot>,
    pub status_dot: Option<Rc<dyn Fn(&App) -> Option<u32>>>,
    pub active_predicate: Option<Rc<dyn Fn(&App) -> bool>>,
    pub on_select_action: Option<Rc<dyn Fn() -> Box<dyn gpui::Action>>>,
    pub on_alt_action: Option<Rc<dyn Fn() -> Box<dyn gpui::Action>>>,
}

impl IconSidebarItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, icon: Icon) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon,
            group: IconSidebarGroup::primary(),
            order: 0,
            target_panel: None,
            toggle_slot: None,
            status_dot: None,
            active_predicate: None,
            on_select_action: None,
            on_alt_action: None,
        }
    }

    pub fn group(mut self, group: IconSidebarGroup) -> Self {
        self.group = group;
        self
    }

    pub fn order(mut self, order: i32) -> Self {
        self.order = order;
        self
    }

    /// Links this sidebar icon to a registered panel ID. Clicking activates the panel
    /// (unless `on_select_action` is explicitly set) and highlights the icon when active.
    pub fn target_panel(mut self, panel_id: impl Into<SharedString>) -> Self {
        self.target_panel = Some(panel_id.into());
        self
    }

    /// Links this sidebar icon to toggle visibility of a dock slot (`MainLeft`,
    /// `MainBottom`, or `MainRight`) and marks the icon active while visible.
    pub fn toggle_slot(mut self, slot: PanelSlot) -> Self {
        self.toggle_slot = Some(slot);
        self
    }

    pub fn status_dot(mut self, color: Option<u32>) -> Self {
        self.status_dot = color.map(|c| {
            let f: Rc<dyn Fn(&App) -> Option<u32>> = Rc::new(move |_| Some(c));
            f
        });
        self
    }

    pub fn status_dot_fn(mut self, f: impl Fn(&App) -> Option<u32> + 'static) -> Self {
        self.status_dot = Some(Rc::new(f));
        self
    }

    pub fn active_fn(mut self, f: impl Fn(&App) -> bool + 'static) -> Self {
        self.active_predicate = Some(Rc::new(f));
        self
    }

    pub fn on_select_action<A: gpui::Action + Clone>(mut self, action: A) -> Self {
        self.on_select_action = Some(Rc::new(move || Box::new(action.clone())));
        self
    }

    pub fn on_alt_action<A: gpui::Action + Clone>(mut self, action: A) -> Self {
        self.on_alt_action = Some(Rc::new(move || Box::new(action.clone())));
        self
    }
}

/// Edge from which a [`OverlayKind::Drawer`] overlay slides out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DrawerEdge {
    Left,
    Right,
    Bottom,
}

/// Presentation kind for a floating [`OverlayPanel`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OverlayKind {
    Modal {
        width: f32,
        max_height: Option<f32>,
        backdrop: bool,
    },
    Popover {
        width: f32,
        max_height: Option<f32>,
        placement: OverlayPlacement,
    },
    Drawer {
        edge: DrawerEdge,
        size: f32,
        backdrop: bool,
    },
}

/// Descriptor for a floating overlay view (modal dialog, anchored dropdown popover, or drawer)
/// registered into an [`super::IslandLayout`].
#[derive(Clone)]
pub struct OverlayPanel {
    pub id: SharedString,
    pub kind: OverlayKind,
    pub view: AnyView,
    pub dismiss_on_escape: bool,
    pub dismiss_on_backdrop: bool,
    pub chrome_frame: bool,
    pub priority: usize,
}

impl OverlayPanel {
    pub fn modal(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            kind: OverlayKind::Modal {
                width: 460.0,
                max_height: None,
                backdrop: true,
            },
            view: view.into(),
            dismiss_on_escape: true,
            dismiss_on_backdrop: true,
            chrome_frame: true,
            priority: 120,
        }
    }

    pub fn popover(id: impl Into<SharedString>, view: impl Into<AnyView>) -> Self {
        Self {
            id: id.into(),
            kind: OverlayKind::Popover {
                width: 260.0,
                max_height: Some(360.0),
                placement: OverlayPlacement::BelowLeft,
            },
            view: view.into(),
            dismiss_on_escape: true,
            dismiss_on_backdrop: true,
            chrome_frame: true,
            priority: 120,
        }
    }

    pub fn drawer(
        id: impl Into<SharedString>,
        edge: DrawerEdge,
        size: f32,
        view: impl Into<AnyView>,
    ) -> Self {
        Self {
            id: id.into(),
            kind: OverlayKind::Drawer {
                edge,
                size: size.max(120.0),
                backdrop: true,
            },
            view: view.into(),
            dismiss_on_escape: true,
            dismiss_on_backdrop: true,
            chrome_frame: true,
            priority: 120,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        let clamped = width.max(120.0);
        match &mut self.kind {
            OverlayKind::Modal { width: w, .. } | OverlayKind::Popover { width: w, .. } => {
                *w = clamped;
            }
            OverlayKind::Drawer { size, .. } => {
                *size = clamped;
            }
        }
        self
    }

    pub fn max_height(mut self, height: f32) -> Self {
        let clamped = height.max(80.0);
        match &mut self.kind {
            OverlayKind::Modal { max_height, .. }
            | OverlayKind::Popover { max_height, .. } => {
                *max_height = Some(clamped);
            }
            OverlayKind::Drawer { size, .. } => {
                *size = clamped;
            }
        }
        self
    }

    pub fn placement(mut self, placement: OverlayPlacement) -> Self {
        if let OverlayKind::Popover { placement: p, .. } = &mut self.kind {
            *p = placement;
        }
        self
    }

    pub fn backdrop(mut self, backdrop: bool) -> Self {
        match &mut self.kind {
            OverlayKind::Modal { backdrop: b, .. }
            | OverlayKind::Drawer { backdrop: b, .. } => {
                *b = backdrop;
            }
            OverlayKind::Popover { .. } => {}
        }
        self
    }

    pub fn dismiss_on_escape(mut self, dismiss: bool) -> Self {
        self.dismiss_on_escape = dismiss;
        self
    }

    pub fn dismiss_on_backdrop(mut self, dismiss: bool) -> Self {
        self.dismiss_on_backdrop = dismiss;
        self
    }

    pub fn chrome_frame(mut self, enabled: bool) -> Self {
        self.chrome_frame = enabled;
        self
    }

    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }
}

/// Shared services and action dispatcher passed to [`IslandViewContributor::register`].
#[derive(Clone)]
pub struct IslandViewContext {
    pub services: ServiceRegistry,
    pub actions: ActionDispatcher,
}

/// Implemented by feature modules to register panels, chrome items, and action handlers
/// into an [`super::IslandLayout`].
pub trait IslandViewContributor: 'static {
    fn contributor_id(&self) -> &'static str;

    fn register(
        &self,
        registrar: &mut IslandRegistrar<'_>,
        ctx: &IslandViewContext,
        cx: &mut App,
    );
}

pub(super) struct RegisteredPanel {
    pub descriptor: PanelDescriptor,
    pub seq: u64,
}

pub(super) struct RegisteredEntry<T> {
    pub item: T,
    pub seq: u64,
}

#[derive(Default)]
pub(super) struct IslandRegistryState {
    next_seq: u64,
    left: Vec<RegisteredPanel>,
    center: Vec<RegisteredPanel>,
    bottom: Vec<RegisteredPanel>,
    right: Vec<RegisteredPanel>,
    topbar: Vec<RegisteredEntry<TopBarItem>>,
    statusbar: Vec<RegisteredEntry<StatusBarItem>>,
    sidebar: Vec<RegisteredEntry<IconSidebarItem>>,
    overlays: Vec<RegisteredEntry<OverlayPanel>>,
    commands: Vec<RegisteredEntry<LayoutCommand>>,
}

impl IslandRegistryState {
    fn take_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        seq
    }

    fn slot_vec_mut(&mut self, slot: PanelSlot) -> &mut Vec<RegisteredPanel> {
        match slot {
            PanelSlot::MainLeft => &mut self.left,
            PanelSlot::MainCenter => &mut self.center,
            PanelSlot::MainBottom => &mut self.bottom,
            PanelSlot::MainRight => &mut self.right,
        }
    }

    pub(super) fn panels_for(&self, slot: PanelSlot) -> &[RegisteredPanel] {
        match slot {
            PanelSlot::MainLeft => &self.left,
            PanelSlot::MainCenter => &self.center,
            PanelSlot::MainBottom => &self.bottom,
            PanelSlot::MainRight => &self.right,
        }
    }

    pub(super) fn find_panel_slot(&self, panel_id: &str) -> Option<PanelSlot> {
        for slot in PanelSlot::ALL {
            if self
                .panels_for(slot)
                .iter()
                .any(|entry| entry.descriptor.id.as_ref() == panel_id)
            {
                return Some(slot);
            }
        }
        None
    }

    pub(super) fn upsert_panel(&mut self, slot: PanelSlot, descriptor: PanelDescriptor) {
        // Ensure a panel ID lives in at most one slot.
        if let Some(prev_slot) = self.find_panel_slot(descriptor.id.as_ref())
            && prev_slot != slot
        {
            self.slot_vec_mut(prev_slot)
                .retain(|entry| entry.descriptor.id != descriptor.id);
        }
        let seq = self.take_seq();
        let list = self.slot_vec_mut(slot);
        if let Some(existing) = list.iter_mut().find(|e| e.descriptor.id == descriptor.id) {
            existing.descriptor = descriptor;
        } else {
            list.push(RegisteredPanel { descriptor, seq });
        }
        list.sort_by_key(|entry| (entry.descriptor.order, entry.seq));
    }

    pub(super) fn remove_panel(&mut self, panel_id: &str) -> Option<PanelSlot> {
        for slot in PanelSlot::ALL {
            let list = self.slot_vec_mut(slot);
            if let Some(idx) = list.iter().position(|e| e.descriptor.id.as_ref() == panel_id) {
                list.remove(idx);
                return Some(slot);
            }
        }
        None
    }

    pub(super) fn upsert_topbar(&mut self, item: TopBarItem) {
        let seq = self.take_seq();
        if let Some(existing) = self.topbar.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.topbar.push(RegisteredEntry { item, seq });
        }
        self.topbar.sort_by_key(|e| (e.item.order, e.seq));
    }

    pub(super) fn upsert_statusbar(&mut self, item: StatusBarItem) {
        let seq = self.take_seq();
        if let Some(existing) = self.statusbar.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.statusbar.push(RegisteredEntry { item, seq });
        }
        self.statusbar.sort_by_key(|e| (e.item.order, e.seq));
    }

    pub(super) fn upsert_sidebar(&mut self, item: IconSidebarItem) {
        let seq = self.take_seq();
        if let Some(existing) = self.sidebar.iter_mut().find(|e| e.item.id == item.id) {
            existing.item = item;
        } else {
            self.sidebar.push(RegisteredEntry { item, seq });
        }
        self.sidebar.sort_by_key(|e| (e.item.order, e.seq));
    }

    pub(super) fn upsert_overlay(&mut self, overlay: OverlayPanel) {
        let seq = self.take_seq();
        if let Some(existing) = self.overlays.iter_mut().find(|e| e.item.id == overlay.id) {
            existing.item = overlay;
        } else {
            self.overlays.push(RegisteredEntry { item: overlay, seq });
        }
    }

    pub(super) fn remove_overlay(&mut self, overlay_id: &str) -> bool {
        if let Some(idx) = self
            .overlays
            .iter()
            .position(|e| e.item.id.as_ref() == overlay_id)
        {
            self.overlays.remove(idx);
            true
        } else {
            false
        }
    }

    pub(super) fn find_overlay(&self, overlay_id: &str) -> Option<&OverlayPanel> {
        self.overlays
            .iter()
            .find(|e| e.item.id.as_ref() == overlay_id)
            .map(|e| &e.item)
    }

    pub(super) fn upsert_command(&mut self, command: LayoutCommand) -> Vec<Shortcut> {
        let seq = self.take_seq();
        let old_shortcuts = if let Some(existing) = self
            .commands
            .iter_mut()
            .find(|e| e.item.id == command.id)
        {
            let prev = std::mem::take(&mut existing.item.shortcuts);
            existing.item = command;
            prev
        } else {
            self.commands.push(RegisteredEntry { item: command, seq });
            Vec::new()
        };
        self.commands.sort_by_key(|e| (e.item.order, e.seq));
        old_shortcuts
    }

    pub(super) fn remove_command(&mut self, command_id: &str) -> Option<LayoutCommand> {
        let idx = self
            .commands
            .iter()
            .position(|e| e.item.id.as_ref() == command_id)?;
        Some(self.commands.remove(idx).item)
    }

    pub(super) fn find_command(&self, command_id: &str) -> Option<&LayoutCommand> {
        self.commands
            .iter()
            .find(|e| e.item.id.as_ref() == command_id)
            .map(|e| &e.item)
    }

    pub(super) fn find_command_mut(&mut self, command_id: &str) -> Option<&mut LayoutCommand> {
        self.commands
            .iter_mut()
            .find(|e| e.item.id.as_ref() == command_id)
            .map(|e| &mut e.item)
    }

    pub(super) fn commands(&self) -> &[RegisteredEntry<LayoutCommand>] {
        &self.commands
    }

    pub(super) fn topbar_items(&self) -> &[RegisteredEntry<TopBarItem>] {
        &self.topbar
    }

    pub(super) fn statusbar_items(&self) -> &[RegisteredEntry<StatusBarItem>] {
        &self.statusbar
    }

    pub(super) fn sidebar_items(&self) -> &[RegisteredEntry<IconSidebarItem>] {
        &self.sidebar
    }

    pub(super) fn find_sidebar_item(&self, item_id: &str) -> Option<&IconSidebarItem> {
        self.sidebar
            .iter()
            .find(|e| e.item.id.as_ref() == item_id)
            .map(|e| &e.item)
    }

    /// Returns grouped main icon-sidebar entries sorted by `(group_order, first_seq)`,
    /// followed by footer entries.
    pub(super) fn grouped_sidebar(&self) -> (Vec<(SharedString, Vec<&IconSidebarItem>)>, Vec<&IconSidebarItem>) {
        let mut main_groups: BTreeMap<(i32, SharedString), Vec<&IconSidebarItem>> = BTreeMap::new();
        let mut footer = Vec::new();
        for entry in &self.sidebar {
            match &entry.item.group {
                IconSidebarGroup::Main { id, order } => {
                    main_groups
                        .entry((*order, id.clone()))
                        .or_default()
                        .push(&entry.item);
                }
                IconSidebarGroup::Footer => footer.push(&entry.item),
            }
        }
        let groups = main_groups
            .into_iter()
            .map(|((_, id), items)| (id, items))
            .collect();
        (groups, footer)
    }
}

/// Scoped registrar handed to [`IslandViewContributor::register`].
///
/// Borrows the layout's registry state and action dispatcher without borrowing the
/// `Entity<IslandLayout>` itself, allowing contributors to freely call `cx.new(...)`.
pub struct IslandRegistrar<'a> {
    state: &'a mut IslandRegistryState,
    actions: &'a ActionDispatcher,
    on_panel_registered: &'a mut Vec<(PanelSlot, SharedString, bool)>,
    on_command_registered: &'a mut Vec<(SharedString, Vec<Shortcut>, Vec<Shortcut>)>,
}

impl<'a> IslandRegistrar<'a> {
    pub(super) fn new(
        state: &'a mut IslandRegistryState,
        actions: &'a ActionDispatcher,
        on_panel_registered: &'a mut Vec<(PanelSlot, SharedString, bool)>,
        on_command_registered: &'a mut Vec<(SharedString, Vec<Shortcut>, Vec<Shortcut>)>,
    ) -> Self {
        Self {
            state,
            actions,
            on_panel_registered,
            on_command_registered,
        }
    }

    pub fn register_main_left(&mut self, panel: MainLeftPanel) {
        self.register_panel(PanelSlot::MainLeft, panel.into_descriptor());
    }

    pub fn register_main_center(&mut self, panel: MainCenterPanel) {
        self.register_panel(PanelSlot::MainCenter, panel.into_descriptor());
    }

    pub fn register_main_bottom(&mut self, panel: MainBottomPanel) {
        self.register_panel(PanelSlot::MainBottom, panel.into_descriptor());
    }

    pub fn register_main_right(&mut self, panel: MainRightPanel) {
        self.register_panel(PanelSlot::MainRight, panel.into_descriptor());
    }

    pub fn register_panel(&mut self, slot: PanelSlot, panel: PanelDescriptor) {
        let id = panel.id.clone();
        let default_open = panel.default_open;
        self.state.upsert_panel(slot, panel);
        self.on_panel_registered.push((slot, id, default_open));
    }

    pub fn register_topbar(&mut self, item: TopBarItem) {
        self.state.upsert_topbar(item);
    }

    pub fn register_statusbar(&mut self, item: StatusBarItem) {
        self.state.upsert_statusbar(item);
    }

    pub fn register_icon_sidebar(&mut self, item: IconSidebarItem) {
        self.state.upsert_sidebar(item);
    }

    pub fn register_overlay(&mut self, overlay: OverlayPanel) {
        self.state.upsert_overlay(overlay);
    }

    pub fn register_command(&mut self, command: LayoutCommand) {
        let id = command.id.clone();
        let new_shortcuts = command.shortcuts.clone();
        let old_shortcuts = self.state.upsert_command(command);
        self.on_command_registered
            .push((id, old_shortcuts, new_shortcuts));
    }

    pub fn on_action<A: gpui::Action>(
        &mut self,
        handler: impl Fn(&A, &mut Window, &mut App) + 'static,
    ) {
        self.actions.on_action(handler);
    }

    pub fn on_entity_action<V: 'static, A: gpui::Action>(
        &mut self,
        entity: &Entity<V>,
        handler: impl Fn(&mut V, &A, &mut Window, &mut Context<V>) + 'static,
    ) {
        self.actions.on_entity_action(entity, handler);
    }
}
