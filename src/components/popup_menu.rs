use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, Context, Pixels, Point, SharedString, Window, div, prelude::*, px, rgb,
};

use super::{Icon, MenuItem, menu_separator};
use crate::theme::ThemePreset;

#[cfg(target_os = "macos")]
mod macos;

type MenuHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// An action shared by the native menu and its GPUI fallback.
#[derive(Clone)]
pub struct PopupMenuAction {
    pub(super) id: SharedString,
    pub(super) label: SharedString,
    pub(super) detail: Option<SharedString>,
    pub(super) icon: Option<Icon>,
    pub(super) checked: bool,
    pub(super) enabled: bool,
    pub(super) command_key: Option<char>,
    pub(super) handler: MenuHandler,
}

impl PopupMenuAction {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        handler: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            icon: None,
            checked: false,
            enabled: true,
            command_key: None,
            handler: Rc::new(handler),
        }
    }

    pub fn in_context<T: 'static>(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        cx: &Context<T>,
        handler: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    ) -> Self {
        let dispatch = cx.listener(move |this, &(), window, cx| handler(this, window, cx));
        Self::new(id, label, move |window, cx| dispatch(&(), window, cx))
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn command_key(mut self, key: char) -> Self {
        self.command_key = Some(key.to_ascii_lowercase());
        self
    }

    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn invoke(&self, window: &mut Window, cx: &mut App) {
        if self.enabled {
            (self.handler)(window, cx);
        }
    }
}

#[derive(Clone)]
pub enum PopupMenuEntry {
    Action(PopupMenuAction),
    Heading(SharedString),
    Separator,
}

impl From<PopupMenuAction> for PopupMenuEntry {
    fn from(action: PopupMenuAction) -> Self {
        Self::Action(action)
    }
}

impl PopupMenuEntry {
    /// Render the same entry inside an existing GPUI menu surface.
    pub fn render(self, theme: ThemePreset) -> AnyElement {
        match self {
            Self::Separator => menu_separator(theme).into_any_element(),
            Self::Heading(title) => div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_size(px(10.))
                .text_color(rgb(theme.palette().text_muted))
                .child(title)
                .into_any_element(),
            Self::Action(action) => {
                let mut row = MenuItem::new(action.id.clone(), action.label.clone())
                    .theme(theme)
                    .disabled(!action.enabled);
                if let Some(icon) = action.icon {
                    row = row.icon(icon);
                }
                if let Some(key) = action.command_key {
                    row = row.shortcut(format!("⌘ {}", key.to_ascii_uppercase()));
                }
                let id = action.id.clone();
                row.render()
                    .debug_selector(move || id.to_string())
                    .when(action.enabled, |row| {
                        row.on_click(move |_, window, cx| action.invoke(window, cx))
                    })
                    .into_any_element()
            }
        }
    }
}

/// Try a macOS context menu at a window-local point. Returns false when
/// the caller should open its GPUI fallback.
pub fn open_context_popup(
    entries: Vec<PopupMenuEntry>,
    position: Point<Pixels>,
    window: &Window,
    cx: &App,
) -> bool {
    open(
        entries.into(),
        Bounds {
            origin: position,
            size: Default::default(),
        },
        false,
        0.,
        window,
        cx,
    )
}

pub(super) fn open(
    entries: Rc<[PopupMenuEntry]>,
    anchor: Bounds<Pixels>,
    above: bool,
    gap: f32,
    window: &Window,
    cx: &App,
) -> bool {
    #[cfg(target_os = "macos")]
    return macos::open(entries, anchor, above, gap, window, cx);

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (entries, anchor, above, gap, window, cx);
        false
    }
}
