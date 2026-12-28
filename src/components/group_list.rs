use super::{Avatar, Button, ButtonKind, ButtonSize, Icon, Popover};
use crate::theme::ThemePreset;
use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt as _, Context, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div,
    px, rgb, rgba,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

/// A group header in a [`GroupList`]: an icon + title row whose trailing
/// actions appear only while hovered. `Folder`/`Folders` header icons follow
/// the group's expand state (closed while collapsed, open once expanded).
#[derive(Clone, Debug)]
pub struct GroupListHeader {
    pub id: SharedString,
    pub icon: Option<Icon>,
    pub avatar: Option<Avatar>,
    pub label: SharedString,
    pub actions: Vec<Icon>,
    /// Menu entries attached to the last trailing action.
    pub menu: Vec<(SharedString, Icon)>,
}

impl GroupListHeader {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            avatar: None,
            label: label.into(),
            actions: Vec::new(),
            menu: Vec::new(),
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Optional leading avatar, displayed in place of the header icon.
    pub fn avatar(mut self, avatar: Avatar) -> Self {
        self.avatar = Some(avatar);
        self
    }

    /// Trailing action icons revealed while the header is hovered.
    pub fn actions(mut self, actions: impl IntoIterator<Item = Icon>) -> Self {
        self.actions = actions.into_iter().collect();
        self
    }
    pub fn menu(mut self, items: impl IntoIterator<Item = (SharedString, Icon)>) -> Self {
        self.menu = items.into_iter().collect();
        self
    }
}

/// One entry inside a [`GroupListGroup`]. While hovered, the leading icon may
/// swap to `hover_icon` and the trailing meta may swap to an `action` icon.
#[derive(Clone, Debug)]
pub struct GroupListItem {
    pub id: SharedString,
    pub icon: Option<Icon>,
    pub label: SharedString,
    pub meta: Option<SharedString>,
    pub meta_color: Option<u32>,
    pub prefix: Option<SharedString>,
    pub prefix_color: Option<u32>,
    pub hover_icon: Option<Icon>,
    pub reserve_icon_space: bool,
    pub action: Option<Icon>,
    pub action_confirmation: Option<SharedString>,
}

impl GroupListItem {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: label.into(),
            meta: None,
            meta_color: None,
            prefix: None,
            prefix_color: None,
            hover_icon: None,
            reserve_icon_space: false,
            action: None,
            action_confirmation: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Keeps a 14px icon slot even when no leading icon is visible.
    pub fn reserve_icon_space(mut self, reserve: bool) -> Self {
        self.reserve_icon_space = reserve;
        self
    }

    /// A short leading label, such as an HTTP method.
    pub fn prefix(mut self, text: impl Into<SharedString>) -> Self {
        self.prefix = Some(text.into());
        self
    }
    pub fn prefix_color(mut self, color: u32) -> Self {
        self.prefix_color = Some(color);
        self
    }
    pub fn meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.meta = Some(meta.into());
        self
    }

    pub fn meta_color(mut self, color: u32) -> Self {
        self.meta_color = Some(color);
        self
    }

    /// Leading icon shown in place of `icon` while the row is hovered,
    /// e.g. a pin shortcut.
    pub fn hover_icon(mut self, icon: Icon) -> Self {
        self.hover_icon = Some(icon);
        self
    }

    /// Requires confirmation in a popover before emitting ItemAction.
    pub fn confirm_action(mut self, title: impl Into<SharedString>) -> Self {
        self.action_confirmation = Some(title.into());
        self
    }

    /// Trailing action icon shown in place of `meta` while the row is hovered,
    /// e.g. a delete shortcut.
    pub fn action(mut self, icon: Icon) -> Self {
        self.action = Some(icon);
        self
    }
}

/// A titled group of [`GroupListItem`]s.
#[derive(Clone, Debug)]
pub struct GroupListGroup {
    pub header: GroupListHeader,
    pub items: Vec<GroupListItem>,
    pub children: Vec<GroupListGroup>,
}

impl GroupListGroup {
    pub fn new(header: GroupListHeader) -> Self {
        Self {
            header,
            items: Vec::new(),
            children: Vec::new(),
        }
    }

    pub fn item(mut self, item: GroupListItem) -> Self {
        self.items.push(item);
        self
    }
}

fn item_equal(a: &GroupListItem, b: &GroupListItem) -> bool {
    a.id == b.id
        && a.icon == b.icon
        && a.label == b.label
        && a.meta == b.meta
        && a.meta_color == b.meta_color
        && a.prefix == b.prefix
        && a.prefix_color == b.prefix_color
        && a.hover_icon == b.hover_icon
        && a.reserve_icon_space == b.reserve_icon_space
        && a.action == b.action
        && a.action_confirmation == b.action_confirmation
}

fn header_equal(a: &GroupListHeader, b: &GroupListHeader) -> bool {
    a.id == b.id
        && a.icon == b.icon
        && a.avatar.is_some() == b.avatar.is_some()
        && a.label == b.label
        && a.actions == b.actions
        && a.menu == b.menu
}

fn groups_equal(a: &[GroupListGroup], b: &[GroupListGroup]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(ga, gb)| {
            header_equal(&ga.header, &gb.header)
                && ga.items.len() == gb.items.len()
                && ga
                    .items
                    .iter()
                    .zip(&gb.items)
                    .all(|(ia, ib)| item_equal(ia, ib))
                && groups_equal(&ga.children, &gb.children)
        })
}

fn contains_item(groups: &[GroupListGroup], id: &SharedString) -> bool {
    groups.iter().any(|group| {
        group.items.iter().any(|item| &item.id == id) || contains_item(&group.children, id)
    })
}

#[derive(Clone, Debug)]
pub enum GroupListEvent {
    /// A group header row was clicked.
    HeaderClicked {
        group: SharedString,
    },
    /// One of a header's hover actions was clicked, by its position in
    /// [`GroupListHeader::actions`].
    HeaderAction {
        group: SharedString,
        index: usize,
    },
    HeaderMenuAction {
        group: SharedString,
        index: usize,
    },
    /// A group header row was right-clicked.
    HeaderContextMenu {
        group: SharedString,
        position: gpui::Point<gpui::Pixels>,
    },
    /// An item was clicked; the list updates its own selection first.
    ItemSelected {
        group: SharedString,
        item: SharedString,
    },
    /// An item row was right-clicked.
    ItemContextMenu {
        group: SharedString,
        item: SharedString,
        position: gpui::Point<gpui::Pixels>,
    },
    /// An item's hover action was clicked, e.g. the delete shortcut.
    ItemAction {
        group: SharedString,
        item: SharedString,
    },
}

struct GroupFoldAnimation {
    opening: bool,
    generation: usize,
    _task: gpui::Task<()>,
}

/// A sidebar source list: titled groups with icon + label + meta rows,
/// quiet hover states that reveal contextual actions, and a highlighted
/// selection pill. Item ids are expected to be unique across groups.
pub struct GroupList {
    groups: Vec<GroupListGroup>,
    selected: Option<SharedString>,
    hovered: Option<SharedString>,
    confirming: Option<SharedString>,
    header_menu: Option<SharedString>,
    collapsed: HashSet<SharedString>,
    body_heights: HashMap<SharedString, Rc<Cell<f32>>>,
    fold_animations: HashMap<SharedString, GroupFoldAnimation>,
    theme: Option<ThemePreset>,
    width: Option<f32>,
    hide_single_group_header: bool,
}

impl EventEmitter<GroupListEvent> for GroupList {}

impl GroupList {
    pub fn new(groups: impl IntoIterator<Item = GroupListGroup>) -> Self {
        Self {
            groups: groups.into_iter().collect(),
            selected: None,
            hovered: None,
            confirming: None,
            header_menu: None,
            collapsed: HashSet::new(),
            body_heights: HashMap::new(),
            fold_animations: HashMap::new(),
            theme: None,
            width: None,
            hide_single_group_header: false,
        }
    }

    fn start_fold_animation(
        &mut self,
        group_id: SharedString,
        opening: bool,
        cx: &mut Context<Self>,
    ) {
        const DURATION: Duration = Duration::from_millis(180);
        let generation = self
            .fold_animations
            .get(&group_id)
            .map_or(0, |anim| anim.generation)
            .wrapping_add(1);
        let id = group_id.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DURATION).await;
            let _ = this.update(cx, |this, cx| {
                if this
                    .fold_animations
                    .get(&id)
                    .is_some_and(|anim| anim.generation == generation)
                {
                    this.fold_animations.remove(&id);
                    cx.notify();
                }
            });
        });
        self.fold_animations.insert(
            group_id,
            GroupFoldAnimation {
                opening,
                generation,
                _task: task,
            },
        );
    }

    pub fn selected(mut self, selected: Option<SharedString>) -> Self {
        self.selected = selected;
        self
    }

    /// Group ids that start collapsed; clicking a header toggles its group.
    pub fn collapsed(mut self, groups: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.collapsed = groups.into_iter().map(Into::into).collect();
        self
    }

    pub fn theme(mut self, theme: ThemePreset) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != Some(theme) {
            self.theme = Some(theme);
            cx.notify();
        }
    }

    pub fn clear_theme(&mut self, cx: &mut Context<Self>) {
        if self.theme.take().is_some() {
            cx.notify();
        }
    }

    /// Fixed width in pixels; by default the list fills its container.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width.max(0.));
        self
    }

    pub fn set_selected(&mut self, selected: Option<SharedString>, cx: &mut Context<Self>) {
        if self.selected != selected {
            self.selected = selected;
            cx.notify();
        }
    }

    /// The currently selected item id, if any.
    pub fn selected_item(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }

    /// Whether a group is currently collapsed.
    pub fn is_collapsed(&self, group: &SharedString) -> bool {
        self.collapsed.contains(group)
    }

    pub fn set_collapsed(
        &mut self,
        group: impl Into<SharedString>,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let group = group.into();
        let changed = if collapsed {
            self.collapsed.insert(group.clone())
        } else {
            self.collapsed.remove(&group)
        };
        if changed {
            self.start_fold_animation(group, !collapsed, cx);
        }
        cx.notify();
    }

    /// Flips a group's collapsed state; the header click does this already.
    pub fn toggle_group(&mut self, group: impl Into<SharedString>, cx: &mut Context<Self>) {
        let group = group.into();
        let opening = self.collapsed.remove(&group);
        if !opening {
            self.collapsed.insert(group.clone());
        }
        self.start_fold_animation(group, opening, cx);
        cx.notify();
    }

    /// Expands all groups (including nested child groups).
    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        if !self.collapsed.is_empty() {
            let expanded: Vec<SharedString> = self.collapsed.drain().collect();
            for group in expanded {
                self.start_fold_animation(group, true, cx);
            }
            cx.notify();
        }
    }

    /// Collapses all groups (including nested child groups).
    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        fn collect(
            groups: &[GroupListGroup],
            newly_collapsed: &mut Vec<SharedString>,
            collapsed: &mut HashSet<SharedString>,
        ) {
            for group in groups {
                if collapsed.insert(group.header.id.clone()) {
                    newly_collapsed.push(group.header.id.clone());
                }
                collect(&group.children, newly_collapsed, collapsed);
            }
        }
        let mut newly_collapsed = Vec::new();
        collect(&self.groups, &mut newly_collapsed, &mut self.collapsed);
        if !newly_collapsed.is_empty() {
            for group in newly_collapsed {
                self.start_fold_animation(group, false, cx);
            }
            cx.notify();
        }
    }

    /// Returns true if all current groups (including nested) are collapsed.
    pub fn all_collapsed(&self) -> bool {
        fn check(groups: &[GroupListGroup], collapsed: &HashSet<SharedString>) -> bool {
            groups.iter().all(|group| {
                collapsed.contains(&group.header.id) && check(&group.children, collapsed)
            })
        }
        !self.groups.is_empty() && check(&self.groups, &self.collapsed)
    }

    pub fn set_hide_single_group_header(&mut self, hide: bool, cx: &mut Context<Self>) {
        if self.hide_single_group_header != hide {
            self.hide_single_group_header = hide;
            cx.notify();
        }
    }

    pub fn set_groups(
        &mut self,
        groups: impl IntoIterator<Item = GroupListGroup>,
        cx: &mut Context<Self>,
    ) {
        let next: Vec<GroupListGroup> = groups.into_iter().collect();
        if groups_equal(&self.groups, &next) {
            return;
        }
        self.groups = next;
        if self
            .confirming
            .as_ref()
            .is_some_and(|id| !contains_item(&self.groups, id))
        {
            self.confirming = None;
        }
        cx.notify();
    }

    fn hovered_row(&mut self, hovered: Option<SharedString>, cx: &mut Context<Self>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }
}

impl Render for GroupList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .id("glass-group-list")
            .when_some(self.width, |list, width| list.w(px(width)))
            .px_2()
            .pt_2()
            .pb_4()
            .flex()
            .flex_col()
            .gap(px(if self.hide_single_group_header { 2. } else { 10. }))
            .text_size(px(13.));

        fn ensure_body_heights(
            groups: &[GroupListGroup],
            heights: &mut HashMap<SharedString, Rc<Cell<f32>>>,
        ) {
            for group in groups {
                heights
                    .entry(group.header.id.clone())
                    .or_insert_with(|| Rc::new(Cell::new(0.)));
                ensure_body_heights(&group.children, heights);
            }
        }
        ensure_body_heights(&self.groups, &mut self.body_heights);

        for group in &self.groups {
            root = root.child(self.render_group(group, 0, cx));
        }

        root
    }
}

impl GroupList {
    fn render_group(
        &self,
        group: &GroupListGroup,
        depth: usize,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let theme = crate::theme::resolve_theme(self.theme, cx);
        let p = theme.palette();
        let dark = theme.is_dark();
        let hover_bg = if dark {
            rgba(0xffffff14)
        } else {
            rgb(p.surface_subtle)
        };
        let liquid = theme.is_liquid_glass();
        let selected_bg = if liquid {
            rgba(if dark { 0x0a84ff2e } else { 0x007aff1f })
        } else if theme.is_solid_ide_dark() {
            rgb(p.accent_tint)
        } else if dark {
            rgba(0xffffff1f)
        } else {
            rgb(p.accent_tint)
        };

        let group_id = group.header.id.clone();
        let header_key = SharedString::from(format!("h:{}", group_id));
        let header_hovered = self.hovered.as_ref() == Some(&header_key)
            || self.header_menu.as_ref() == Some(&group_id);
        let mut header = div()
            .id(header_key.clone())
            .debug_selector({
                let id = group_id.clone();
                move || format!("group-list-header:{id}").into()
            })
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .rounded(px(if liquid { 10. } else { 7. }))
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(p.text_muted))
            .cursor_pointer()
            .when(header_hovered, |row| row.bg(hover_bg))
            .on_hover(cx.listener({
                let key = header_key.clone();
                move |this, hovered: &bool, _, cx| {
                    this.hovered_row(hovered.then(|| key.clone()), cx);
                }
            }))
            .on_click(cx.listener({
                let group_id = group_id.clone();
                move |this, _, _, cx| {
                    this.toggle_group(group_id.clone(), cx);
                    cx.emit(GroupListEvent::HeaderClicked {
                        group: group_id.clone(),
                    });
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener({
                    let group_id = group_id.clone();
                    move |this, event: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.header_menu = None;
                        this.confirming = None;
                        cx.emit(GroupListEvent::HeaderContextMenu {
                            group: group_id.clone(),
                            position: event.position,
                        });
                        cx.notify();
                    }
                }),
            );
        if let Some(avatar) = &group.header.avatar {
            header = header.child(avatar.clone().size(18.).theme(crate::theme::resolve_theme(self.theme, cx)).render());
        } else if let Some(icon) = group.header.icon {
            // Folder headers follow the expand state like the directory
            // tree: closed folder while collapsed, open folder once shown.
            let icon = match icon {
                Icon::Folder | Icon::Folders if self.collapsed.contains(&group_id) => Icon::Folder,
                Icon::Folder | Icon::Folders => Icon::FolderOpen,
                other => other,
            };
            header = header.child(icon.render(15.));
        }
        header = header.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .child(group.header.label.clone()),
        );
        if header_hovered {
            for (index, icon) in group.header.actions.iter().enumerate() {
                let action = div()
                    .id(SharedString::from(format!(
                        "glass-group-list-header-action-{}-{index}",
                        group_id
                    )))
                    .debug_selector({
                        let group = group_id.clone();
                        move || format!("group-list-header-action:{group}:{index}")
                    })
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_color(rgb(p.text_muted))
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(if dark {
                                rgba(0xffffff1f)
                            } else {
                                rgb(p.border)
                            })
                            .text_color(rgb(p.text))
                    })
                    .child(icon.render(14.));
                if index + 1 == group.header.actions.len() && !group.header.menu.is_empty() {
                    let mut menu = div().flex().flex_col().gap_1();
                    for (menu_index, (label, menu_icon)) in group.header.menu.iter().enumerate() {
                        menu = menu.child(
                            div()
                                .id(("header-menu-entry", menu_index))
                                .debug_selector({
                                    let group = group_id.clone();
                                    move || format!("group-list-menu:{group}:{menu_index}")
                                })
                                .px_2()
                                .py_2()
                                .rounded(px(5.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .text_color(rgb(if *menu_icon == Icon::Trash {
                                    crate::theme::resolve_theme(self.theme, cx).tokens().danger
                                } else {
                                    p.text
                                }))
                                .hover(|style| style.bg(rgb(p.surface_subtle)))
                                .child(menu_icon.render(14.))
                                .child(label.clone())
                                .on_click(cx.listener({
                                    let group = group_id.clone();
                                    move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.header_menu = None;
                                        cx.emit(GroupListEvent::HeaderMenuAction {
                                            group: group.clone(),
                                            index: menu_index,
                                        });
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    let weak = cx.entity().downgrade();
                    let menu_group = group_id.clone();
                    header = header.child(
                        Popover::new(
                            SharedString::from(format!("header-menu:{group_id}")),
                            action,
                            menu,
                        )
                        .open(self.header_menu.as_ref() == Some(&group_id))
                        .trigger_height(22.)
                        .width(190.)
                        .padding(4.)
                        .theme(crate::theme::resolve_theme(self.theme, cx))
                        .on_open_change(move |open, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.header_menu = open.then(|| menu_group.clone());
                                cx.notify();
                            });
                        }),
                    );
                } else {
                    header = header.child(action.on_click(cx.listener({
                        let group_id = group_id.clone();
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(GroupListEvent::HeaderAction {
                                group: group_id.clone(),
                                index,
                            });
                            cx.notify();
                        }
                    })));
                }
            }
        }
        let is_collapsed = self.collapsed.contains(&group_id);
        let mut section = div()
            .when(depth > 0, |section| section.ml(px(14.)))
            .flex()
            .flex_col()
            .gap(px(2.))
            .when(
                !(depth == 0
                    && self.hide_single_group_header
                    && self.groups.len() == 1
                    && !is_collapsed),
                |section| section.child(header),
            );

        let anim = self.fold_animations.get(&group_id);
        if is_collapsed && anim.is_none() {
            return section;
        }

        let mut body = div().w_full().flex().flex_col().gap(px(2.));

        for item in &group.items {
            let item_id = item.id.clone();
            let item_key = SharedString::from(format!("i:{}", item_id));
            let item_hovered = self.hovered.as_ref() == Some(&item_key);
            let is_selected = self.selected.as_ref() == Some(&item_id);
            let mut row = div()
                .id(item_key.clone())
                .w_full()
                .h(px(34.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(if liquid { 10. } else { 7. }))
                .text_size(px(13.))
                .text_color(rgb(p.text))
                .cursor_pointer()
                .when(is_selected, |row| {
                    row.bg(selected_bg).when(liquid, |row| {
                        row.border_1().border_color(rgba(theme.glass_line()))
                    })
                })
                .when(item_hovered && !is_selected, |row| row.bg(hover_bg))
                .on_hover(cx.listener({
                    let key = item_key.clone();
                    move |this, hovered: &bool, _, cx| {
                        this.hovered_row(hovered.then(|| key.clone()), cx);
                    }
                }))
                .on_click(cx.listener({
                    let group_id = group_id.clone();
                    let item_id = item_id.clone();
                    move |this, _, _, cx| {
                        this.selected = Some(item_id.clone());
                        cx.emit(GroupListEvent::ItemSelected {
                            group: group_id.clone(),
                            item: item_id.clone(),
                        });
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener({
                        let group_id = group_id.clone();
                        let item_id = item_id.clone();
                        move |this, event: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.header_menu = None;
                            this.confirming = None;
                            cx.emit(GroupListEvent::ItemContextMenu {
                                group: group_id.clone(),
                                item: item_id.clone(),
                                position: event.position,
                            });
                            cx.notify();
                        }
                    }),
                );
            let leading_icon = if item_hovered {
                item.hover_icon.or(item.icon)
            } else {
                item.icon
            };
            if let Some(icon) = leading_icon {
                let leading = div()
                    .size(px(14.))
                    .flex_shrink_0()
                    .text_color(rgb(if icon == Icon::Spinner {
                        p.accent
                    } else if let Some(color) = item.meta_color {
                        color
                    } else if is_selected {
                        p.text
                    } else {
                        theme.tokens().text_secondary
                    }));
                row = if matches!(icon, Icon::Spinner) {
                    row.child(leading.child(icon.render(14.).with_animation(
                        SharedString::from(format!("group-list-running:{}", item.id)),
                        Animation::new(std::time::Duration::from_millis(900)).repeat(),
                        |icon, delta| {
                            icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::TAU * delta,
                            )))
                        },
                    )))
                } else {
                    row.child(leading.child(icon.render(14.)))
                };
            } else if item.reserve_icon_space {
                row = row.child(div().size(px(14.)).flex_shrink_0());
            }
            if let Some(prefix) = &item.prefix {
                row = row.child(
                    div()
                        .w(px(38.))
                        .flex_shrink_0()
                        .font_family("Menlo")
                        .text_size(px(10.))
                        .text_color(rgb(item.prefix_color.unwrap_or(p.text_muted)))
                        .child(prefix.clone()),
                );
            }
            row = row.child(
                div()
                    .id(SharedString::from(format!("group-list-label:{}", item.id)))
                    .debug_selector({
                        let id = item.id.clone();
                        move || format!("group-list-label:{id}").into()
                    })
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .when(is_selected, |el| el.font_weight(gpui::FontWeight::MEDIUM))
                    .child(item.label.clone()),
            );
            let trailing_action = (item_hovered || self.confirming.as_ref() == Some(&item_id))
                .then_some(item.action)
                .flatten();
            if let Some(action) = trailing_action {
                let trigger = div()
                    .id(SharedString::from(format!(
                        "glass-group-list-item-action-{}",
                        item_id
                    )))
                    .debug_selector({
                        let id = item_id.clone();
                        move || format!("group-list-action:{id}").into()
                    })
                    .size(px(22.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .text_color(rgb(p.text_muted))
                    .cursor_pointer()
                    .hover(move |style| {
                        style
                            .bg(if dark {
                                rgba(0xffffff1f)
                            } else {
                                rgb(p.border)
                            })
                            .text_color(rgb(p.text))
                    })
                    .child(action.render(14.));
                if let Some(title) = &item.action_confirmation {
                    let group = group_id.clone();
                    let id = item_id.clone();
                    let content = div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(title.clone()),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.text_muted))
                                .child("删除后无法恢复。"),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(
                                    Button::new("取消")
                                        .kind(ButtonKind::Gray)
                                        .size(ButtonSize::Small)
                                        .theme(theme)
                                        .render()
                                        .debug_selector(|| "group-list-cancel".into())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirming = None;
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("删除")
                                        .kind(ButtonKind::Danger)
                                        .size(ButtonSize::Small)
                                        .theme(theme)
                                        .render()
                                        .debug_selector(|| "group-list-confirm".into())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if this.confirming.as_ref() == Some(&id) {
                                                this.confirming = None;
                                                cx.emit(GroupListEvent::ItemAction {
                                                    group: group.clone(),
                                                    item: id.clone(),
                                                });
                                                cx.notify();
                                            }
                                        })),
                                ),
                        );
                    let weak = cx.entity().downgrade();
                    let id = item_id.clone();
                    row = row.child(
                        Popover::new(
                            SharedString::from(format!("group-list-confirm:{item_id}")),
                            trigger,
                            content,
                        )
                        .open(self.confirming.as_ref() == Some(&item_id))
                        .width(240.)
                        .trigger_height(22.)
                        .theme(theme)
                        .on_open_change(move |open, _, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.confirming = open.then(|| id.clone());
                                cx.notify();
                            });
                        }),
                    );
                } else {
                    row = row.child(trigger.on_click(cx.listener({
                        let group = group_id.clone();
                        let item = item_id.clone();
                        move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(GroupListEvent::ItemAction {
                                group: group.clone(),
                                item: item.clone(),
                            });
                        }
                    })));
                }
            } else if let Some(meta) = &item.meta {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .pr_1()
                        .text_size(px(11.))
                        .text_color(rgb(item.meta_color.unwrap_or(theme.tokens().text_secondary)))
                        .child(meta.clone()),
                );
            }
            body = body.child(row);
        }
        if !group.children.is_empty() {
            body = body.child(
                div()
                    .w_full()
                    .pt(px(8.))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(
                        group
                            .children
                            .iter()
                            .map(|child| self.render_group(child, depth + 1, cx)),
                    ),
            );
        }

        let height_cell = self.body_heights[&group_id].clone();
        let measure = height_cell.clone();
        let measured_body = body.relative().child(
            canvas(
                move |bounds, _, _| measure.set(f32::from(bounds.size.height)),
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        );
        if let Some(anim) = anim {
            let opening = anim.opening;
            let generation = anim.generation;
            section = section.child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .child(measured_body)
                    .with_animation(
                        SharedString::from(format!("group-fold-{group_id}-{generation}")),
                        Animation::new(Duration::from_millis(180))
                            .with_easing(gpui::ease_out_quint()),
                        move |wrapper, delta| {
                            let t = if opening { delta } else { 1. - delta };
                            let h = height_cell.get();
                            if h > 0. {
                                wrapper.max_h(px((h * t).max(0.))).opacity(0.25 + 0.75 * t)
                            } else {
                                wrapper.opacity(t)
                            }
                        },
                    ),
            );
        } else {
            section = section.child(measured_body);
        }
        section
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn project_more_menu_keeps_header_open_and_emits_selected_entry(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let (list, window) = cx.add_window_view(|_, _| {
            GroupList::new([GroupListGroup::new(
                GroupListHeader::new("project", "Project")
                    .actions([Icon::Plus, Icon::More])
                    .menu([
                        ("设置分组".into(), Icon::Folders),
                        ("移除项目".into(), Icon::Trash),
                    ]),
            )])
            .width(260.)
        });
        let received = Rc::new(Cell::new(None));
        let captured = received.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&list, move |_, event, _| {
                if let GroupListEvent::HeaderMenuAction { index, .. } = event {
                    captured.set(Some(*index));
                }
            })
        });
        list.update(window, |list, cx| {
            list.hovered = Some("h:project".into());
            cx.notify();
        });
        let more = window
            .debug_bounds("group-list-header-action:project:1")
            .unwrap();
        window.simulate_click(more.center(), Default::default());
        list.update(window, |list, cx| {
            list.hovered = None;
            cx.notify();
        });
        assert!(window.debug_bounds("group-list-menu:project:1").is_some());
        let remove = window.debug_bounds("group-list-menu:project:1").unwrap();
        window.simulate_click(remove.center(), Default::default());
        assert_eq!(received.get(), Some(1));
        list.read_with(window, |list, _| {
            assert!(list.header_menu.is_none());
            assert!(!list.collapsed.contains("project"));
        });
    }

    #[gpui::test]
    fn nested_groups_collapse_independently_and_preserve_confirmation(
        cx: &mut gpui::TestAppContext,
    ) {
        let groups = || {
            let mut parent = GroupListGroup::new(GroupListHeader::new("feature", "Feature"));
            parent.children.push(
                GroupListGroup::new(GroupListHeader::new("idl", "idl")).item(
                    GroupListItem::new("session", "Session")
                        .action(Icon::Trash)
                        .confirm_action("Delete?"),
                ),
            );
            vec![parent]
        };
        let (list, window) = cx.add_window_view(|_, _| GroupList::new(groups()));
        list.update(window, |_, cx| cx.notify());
        assert!(window.debug_bounds("group-list-label:session").is_some());
        list.update(window, |list, cx| {
            list.confirming = Some("session".into());
            list.set_groups(groups(), cx);
            assert!(list.confirming.is_some());
            list.toggle_group("feature", cx);
        });
        window
            .background_executor
            .advance_clock(Duration::from_millis(200));
        window.run_until_parked();
        assert!(window.debug_bounds("group-list-header:idl").is_none());
        assert!(window.debug_bounds("group-list-label:session").is_none());
        list.update(window, |list, cx| {
            list.confirming = None;
            list.toggle_group("feature", cx);
            list.toggle_group("idl", cx);
        });
        window
            .background_executor
            .advance_clock(Duration::from_millis(200));
        window.run_until_parked();
        assert!(window.debug_bounds("group-list-header:idl").is_some());
        assert!(window.debug_bounds("group-list-label:session").is_none());
        list.update(window, |list, cx| list.toggle_group("idl", cx));
        window.run_until_parked();
        assert!(window.debug_bounds("group-list-label:session").is_some());
    }

    #[gpui::test]
    fn action_popover_only_emits_after_confirmation(cx: &mut gpui::TestAppContext) {
        use std::{cell::Cell, rc::Rc};
        let (list, window) = cx.add_window_view(|_, _| {
            GroupList::new([
                GroupListGroup::new(GroupListHeader::new("project", "Project")).item(
                    GroupListItem::new("session", "Session")
                        .action(Icon::Trash)
                        .confirm_action("删除此会话？"),
                ),
            ])
            .width(260.)
        });
        let events = Rc::new(Cell::new(0));
        let received = events.clone();
        let _subscription = window.update(|_, cx| {
            cx.subscribe(&list, move |_, event, _| {
                if matches!(event, GroupListEvent::ItemAction { .. }) {
                    received.set(received.get() + 1);
                }
            })
        });
        list.update(window, |list, cx| {
            list.hovered = Some("i:session".into());
            cx.notify();
        });
        let action = window.debug_bounds("group-list-action:session").unwrap();
        window.simulate_click(action.center(), gpui::Modifiers::default());
        assert_eq!(events.get(), 0);
        assert!(list.read_with(window, |list, _| list.confirming.is_some()));
        let cancel = window.debug_bounds("group-list-cancel").unwrap();
        window.simulate_click(cancel.center(), gpui::Modifiers::default());
        assert_eq!(events.get(), 0);
        list.update(window, |list, cx| {
            list.hovered = Some("i:session".into());
            cx.notify();
        });
        let action = window.debug_bounds("group-list-action:session").unwrap();
        window.simulate_click(action.center(), gpui::Modifiers::default());
        let confirm = window.debug_bounds("group-list-confirm").unwrap();
        window.simulate_click(confirm.center(), gpui::Modifiers::default());
        assert_eq!(events.get(), 1);
    }

    #[gpui::test]
    fn reserved_icon_slot_keeps_labels_stable_when_running(cx: &mut gpui::TestAppContext) {
        let groups = |running| {
            let mut item = GroupListItem::new("session", "Session").reserve_icon_space(true);
            if running {
                item = item.icon(Icon::Spinner);
            }
            [GroupListGroup::new(GroupListHeader::new("project", "Project")).item(item)]
        };
        let (list, window) = cx.add_window_view(|_, _| GroupList::new(groups(false)));
        list.update(window, |_, cx| cx.notify());
        let idle = window.debug_bounds("group-list-label:session").unwrap();
        list.update(window, |list, cx| list.set_groups(groups(true), cx));
        let running = window.debug_bounds("group-list-label:session").unwrap();
        assert_eq!(idle, running);
        list.update(window, |list, cx| list.set_groups(groups(false), cx));
        assert_eq!(
            idle,
            window.debug_bounds("group-list-label:session").unwrap()
        );
    }

    #[gpui::test]
    fn expand_and_collapse_all_cover_nested_groups_and_right_click_emits_context_events(
        cx: &mut gpui::TestAppContext,
    ) {
        let mut nested = GroupListGroup::new(GroupListHeader::new("parent", "Parent"));
        nested.children.push(
            GroupListGroup::new(GroupListHeader::new("child", "Child"))
                .item(GroupListItem::new("session-1", "Session 1")),
        );
        let (list, window) = cx.add_window_view(|_, _| GroupList::new([nested]));
        let events: std::rc::Rc<std::cell::RefCell<Vec<String>>> = Default::default();
        let seen = events.clone();
        list.update(window, |_, cx| {
            cx.subscribe_self(move |_, event, _| match event {
                GroupListEvent::HeaderContextMenu { group, .. } => {
                    seen.borrow_mut().push(format!("header:{group}"));
                }
                GroupListEvent::ItemContextMenu { group, item, .. } => {
                    seen.borrow_mut().push(format!("item:{group}:{item}"));
                }
                _ => {}
            })
            .detach();
            cx.notify();
        });

        let item_bounds = window.debug_bounds("group-list-label:session-1").unwrap();
        window.simulate_mouse_down(
            item_bounds.center(),
            gpui::MouseButton::Right,
            gpui::Modifiers::default(),
        );
        assert_eq!(events.borrow().as_slice(), &["item:child:session-1"]);

        list.update(window, |list, cx| {
            assert!(!list.all_collapsed());
            list.collapse_all(cx);
            assert!(list.all_collapsed());
            assert!(list.is_collapsed(&"parent".into()));
            assert!(list.is_collapsed(&"child".into()));
        });
        window
            .background_executor
            .advance_clock(Duration::from_millis(200));
        window.run_until_parked();
        assert!(window.debug_bounds("group-list-label:session-1").is_none());

        list.update(window, |list, cx| {
            list.expand_all(cx);
            assert!(!list.all_collapsed());
            assert!(!list.is_collapsed(&"parent".into()));
            assert!(!list.is_collapsed(&"child".into()));
        });
        assert!(window.debug_bounds("group-list-label:session-1").is_some());
    }
}
