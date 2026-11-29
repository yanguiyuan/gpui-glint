use std::{cell::Cell, rc::Rc};

use gpui::{App, AppContext, Bounds, Pixels, Window};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained, sel,
};
use objc2_app_kit::{
    NSControlStateValueOff, NSControlStateValueOn, NSImage, NSMenu, NSMenuItem, NSView,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Icon, PopupMenuEntry};

define_class!(
    // SAFETY: NSObject supports subclassing. The target and its ivars are main-thread only.
    #[unsafe(super = NSObject)]
    #[name = "GlintPopupMenuTarget"]
    #[thread_kind = MainThreadOnly]
    #[ivars = Cell<Option<usize>>]
    struct MenuTarget;

    impl MenuTarget {
        // SAFETY: AppKit calls this action with the selected NSMenuItem.
        #[unsafe(method(glintChooseMenuItem:))]
        fn choose(&self, item: &NSMenuItem) {
            self.ivars().set(usize::try_from(item.tag()).ok());
        }
    }
);

fn host_view(window: &Window) -> Option<Retained<NSView>> {
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // SAFETY: GPUI hands out a live NSView while the window is borrowed. Retain it for tracking.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
}

pub(super) fn open(
    entries: Rc<[PopupMenuEntry]>,
    anchor: Bounds<Pixels>,
    above: bool,
    gap: f32,
    window: &Window,
    cx: &App,
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(view) = host_view(window) else {
        return false;
    };
    let handle = window.window_handle();
    // AppKit runs a nested tracking loop. Leave GPUI's event/window borrows before entering it.
    cx.spawn(async move |cx| {
        let (menu, target) = build_menu(&entries, mtm);
        menu.setMinimumWidth(f64::from(f32::from(anchor.size.width)));
        let x = f64::from(f32::from(anchor.left()));
        let y = if above {
            f64::from(f32::from(anchor.top()) - gap) - menu.size().height
        } else {
            f64::from(f32::from(anchor.bottom()) + gap)
        };
        let bounds = view.bounds();
        let point = NSPoint::new(
            bounds.origin.x + x,
            if view.isFlipped() {
                bounds.origin.y + y
            } else {
                bounds.origin.y + bounds.size.height - y
            },
        );
        menu.popUpMenuPositioningItem_atLocation_inView(None, point, Some(&view));

        if let Some(PopupMenuEntry::Action(action)) =
            target.ivars().get().and_then(|index| entries.get(index))
        {
            let _ = cx.update_window(handle, |_, window, cx| action.invoke(window, cx));
        }
    })
    .detach();
    true
}

fn build_menu(
    entries: &[PopupMenuEntry],
    mtm: MainThreadMarker,
) -> (Retained<NSMenu>, Retained<MenuTarget>) {
    // SAFETY: Initialize the allocated NSObject subclass after installing its ivars.
    let target: Retained<MenuTarget> = unsafe {
        msg_send![
            super(MenuTarget::alloc(mtm).set_ivars(Cell::new(None))),
            init
        ]
    };
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    menu.setAutoenablesItems(false);
    // SAFETY: This is NSObject's class-level selector availability query.
    let has_symbols: bool = unsafe {
        msg_send![NSImage::class(), respondsToSelector: sel!(imageWithSystemSymbolName:accessibilityDescription:)]
    };
    for (index, row) in entries.iter().enumerate() {
        let (label, action) = match row {
            PopupMenuEntry::Separator => {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            }
            PopupMenuEntry::Heading(title) => (title, None),
            PopupMenuEntry::Action(action) => (&action.label, Some(action)),
        };
        let selector = action.map(|_| sel!(glintChooseMenuItem:));
        let key = action
            .and_then(|action| action.command_key)
            .map_or_else(String::new, |key| key.to_string());
        // SAFETY: The selector, when present, matches the action declared on MenuTarget.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(label),
                selector,
                &NSString::from_str(&key),
            )
        };
        item.setEnabled(action.is_some_and(|action| action.enabled));
        if let Some(action) = action {
            item.setTag(index as isize);
            item.setState(if action.checked {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            // SAFETY: The target stays retained until the menu ends tracking.
            unsafe { item.setTarget(Some(&target)) };
            if let Some(detail) = &action.detail {
                let detail = NSString::from_str(detail);
                item.setToolTip(Some(&detail));
                if item.respondsToSelector(sel!(setSubtitle:)) {
                    item.setSubtitle(Some(&detail));
                }
            }
            if has_symbols && let Some(symbol) = action.icon.and_then(system_symbol) {
                let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(symbol),
                    None,
                );
                item.setImage(image.as_deref());
            }
        }
        menu.addItem(&item);
    }
    (menu, target)
}

fn system_symbol(icon: Icon) -> Option<&'static str> {
    match icon {
        Icon::Folder => Some("folder"),
        Icon::FolderOpen => Some("folder"),
        Icon::Folders => Some("folder.badge.plus"),
        Icon::Globe => Some("globe"),
        Icon::Box => Some("shippingbox"),
        Icon::Close => Some("xmark"),
        _ => None,
    }
}
