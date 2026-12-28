use crate::navigation::ModuleKind;
use gpui::{
    AnyView, App, AppContext, Bounds, Context, Entity, Render, TitlebarOptions, WeakEntity,
    Window, WindowBounds, WindowHandle, WindowOptions, div, point, prelude::*, px, rgb, size,
};
use gpui_glint::theme::ThemePreset;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShellMode {
    #[default]
    FullMain,
    SplitPrimary(crate::navigation::Route),
    SplitSecondary(crate::navigation::Route),
    PopoutWindow,
}

impl ShellMode {
    pub fn surface_key(self) -> &'static str {
        match self {
            Self::FullMain => "full",
            Self::SplitPrimary(_) => "split-primary",
            Self::SplitSecondary(_) => "split-secondary",
            Self::PopoutWindow => "popout",
        }
    }
}

pub type ShellModeMap = Rc<RefCell<HashMap<ModuleKind, ShellMode>>>;

pub fn get_shell_mode(map: &ShellModeMap, kind: ModuleKind) -> ShellMode {
    map.borrow().get(&kind).copied().unwrap_or(ShellMode::FullMain)
}

pub fn set_shell_mode(map: &ShellModeMap, kind: ModuleKind, mode: ShellMode) {
    map.borrow_mut().insert(kind, mode);
}

pub struct PopoutWindowView {
    content: AnyView,
    theme: ThemePreset,
}

impl PopoutWindowView {
    pub fn set_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme != theme {
            self.theme = theme;
            cx.notify();
        }
    }
}

impl Render for PopoutWindowView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(self.theme.palette().canvas))
            .child(self.content.clone())
    }
}

pub struct PopoutHandle {
    pub window: WindowHandle<PopoutWindowView>,
    pub view: Entity<PopoutWindowView>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub raw_handle: Option<gpui_glint::components::wry::raw_window_handle::RawWindowHandle>,
}

pub fn open_popout_window(
    module: ModuleKind,
    content: AnyView,
    theme: ThemePreset,
    workbench: WeakEntity<super::Workbench>,
    cx: &mut App,
) -> Option<PopoutHandle> {
    let title = format!("Glint Workbench · {}", module.label());
    let bounds = Bounds::centered(None, size(px(1160.), px(780.)), cx);
    let mut created_view: Option<Entity<PopoutWindowView>> = None;
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    let mut created_raw_handle: Option<
        gpui_glint::components::wry::raw_window_handle::RawWindowHandle,
    > = None;
    let result = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(640.), px(460.))),
            titlebar: Some(TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(16.), px(14.))),
            }),
            ..Default::default()
        },
        |window, cx| {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            {
                created_raw_handle =
                    gpui_glint::components::wry::raw_window_handle::HasWindowHandle::window_handle(
                        &*window,
                    )
                    .ok()
                    .map(|h| h.as_raw());
            }
            let view = cx.new(|_| PopoutWindowView { content, theme });
            created_view = Some(view.clone());
            let weak_wb = workbench.clone();
            window.on_window_should_close(cx, move |_, cx| {
                let _ = weak_wb.update(cx, |wb, cx| {
                    wb.on_popout_closed(module, cx);
                });
                true
            });
            view
        },
    );
    match (result, created_view) {
        (Ok(window), Some(view)) => Some(PopoutHandle {
            window,
            view,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            raw_handle: created_raw_handle,
        }),
        (Err(err), _) => {
            tracing::warn!(module = ?module, error = %err, "failed to open popout window");
            None
        }
        _ => None,
    }
}
