//! Optional native child WebView. Keep one Entity per parent Window and hide it
//! when its layout node is removed. Native views sit above GPUI-painted overlays.
use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Window, canvas, div, px, rgb,
};
use std::{cell::RefCell, rc::Rc};
pub use wry;
use wry::raw_window_handle::HasWindowHandle;

pub struct WebView {
    native: Rc<wry::WebView>,
    focus: FocusHandle,
    visible: bool,
    corner_radius: Rc<RefCell<f32>>,
    bounds: Rc<RefCell<Option<gpui::Bounds<gpui::Pixels>>>>,
    attached_raw_handle: Rc<RefCell<Option<wry::raw_window_handle::RawWindowHandle>>>,
    error: Rc<RefCell<Option<String>>>,
}
impl WebView {
    /// Configure navigation, IPC and permissions on the builder before creating.
    /// Must be called on the UI thread with the owning live Window.
    pub fn new(
        builder: wry::WebViewBuilder<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self, String> {
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let raw_handle = handle.as_raw();
        let native = builder
            .with_visible(false)
            .build_as_child(&handle)
            .map_err(|e| e.to_string())?;
        Ok(Self::from_native_in_window(native, raw_handle, cx))
    }
    /// Wrap a Wry child view already created for this window on the UI thread.
    pub fn from_native(native: wry::WebView, cx: &mut Context<Self>) -> Self {
        Self::from_native_inner(native, None, cx)
    }
    /// Wrap a Wry child view already created for `raw_handle` on the UI thread.
    pub fn from_native_in_window(
        native: wry::WebView,
        raw_handle: wry::raw_window_handle::RawWindowHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::from_native_inner(native, Some(raw_handle), cx)
    }
    fn from_native_inner(
        native: wry::WebView,
        raw_handle: Option<wry::raw_window_handle::RawWindowHandle>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            native: Rc::new(native),
            focus: cx.focus_handle(),
            visible: true,
            corner_radius: Rc::new(RefCell::new(0.0)),
            bounds: Rc::new(RefCell::new(None)),
            attached_raw_handle: Rc::new(RefCell::new(raw_handle)),
            error: Rc::new(RefCell::new(None)),
        }
    }
    /// Reparent the underlying native child view to another live GPUI window.
    /// Safe to call repeatedly; no-ops if already attached to `raw_handle`.
    pub fn reparent_to_raw_handle(
        &self,
        raw_handle: wry::raw_window_handle::RawWindowHandle,
    ) -> Result<(), String> {
        if self.attached_raw_handle.borrow().as_ref() == Some(&raw_handle) {
            return Ok(());
        }
        reparent_native(&self.native, raw_handle).map_err(|e| e.to_string())?;
        *self.attached_raw_handle.borrow_mut() = Some(raw_handle);
        *self.bounds.borrow_mut() = None;
        Ok(())
    }
    pub fn with_corner_radius(self, radius: f32) -> Self {
        *self.corner_radius.borrow_mut() = radius.max(0.0);
        self
    }
    pub fn set_corner_radius(&mut self, radius: f32, cx: &mut Context<Self>) {
        let clamped = radius.max(0.0);
        if (*self.corner_radius.borrow() - clamped).abs() > f32::EPSILON {
            *self.corner_radius.borrow_mut() = clamped;
            *self.bounds.borrow_mut() = None;
            cx.notify();
        }
    }
    /// Passive HTML document: scripts, navigations, new windows and downloads disabled.
    /// Use `new` with a host-configured builder for interactive browser behavior.
    pub fn html(html: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<Self, String> {
        Self::new(
            wry::WebViewBuilder::new()
                .with_html(html)
                .with_incognito(true)
                .with_javascript_disabled()
                .with_navigation_handler(|url| url == "about:blank")
                .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
                .with_download_started_handler(|_, _| false),
            window,
            cx,
        )
    }
    /// Create a passive HTML view entity while preserving native initialization errors.
    pub fn html_entity(
        html: &str,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        Self::html_entity_with_scripts(html, false, window, cx)
    }
    /// HTML preview with JavaScript enabled for animations and in-page interactions.
    /// Navigation, new windows and downloads remain disabled.
    pub fn interactive_html_entity(
        html: &str,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        Self::html_entity_with_scripts(html, true, window, cx)
    }
    fn html_entity_with_scripts(
        html: &str,
        scripts: bool,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Result<Entity<Self>, String> {
        use gpui::AppContext;
        let handle = window.window_handle().map_err(|e| e.to_string())?;
        let mut builder = wry::WebViewBuilder::new()
            .with_html(html)
            .with_incognito(true)
            .with_navigation_handler(|url| url == "about:blank" || url.starts_with("about:blank#"))
            .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
            .with_download_started_handler(|_, _| false)
            .with_visible(false);
        if !scripts {
            builder = builder.with_javascript_disabled();
        }
        let native = builder.build_as_child(&handle).map_err(|e| e.to_string())?;
        Ok(cx.new(|cx| Self::from_native(native, cx)))
    }
    pub fn load_html(&mut self, html: &str, cx: &mut Context<Self>) -> Result<(), String> {
        self.native.load_html(html).map_err(|e| e.to_string())?;
        *self.error.borrow_mut() = None;
        cx.notify();
        Ok(())
    }
    pub fn load_url(&mut self, url: &str, cx: &mut Context<Self>) -> Result<(), String> {
        self.native.load_url(url).map_err(|e| e.to_string())?;
        *self.error.borrow_mut() = None;
        cx.notify();
        Ok(())
    }
    pub fn reload(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        self.native.reload().map_err(|e| e.to_string())?;
        *self.error.borrow_mut() = None;
        cx.notify();
        Ok(())
    }
    pub fn evaluate_script(&self, js: &str) -> Result<(), String> {
        self.native.evaluate_script(js).map_err(|e| e.to_string())
    }
    pub fn zoom(&self, scale_factor: f64) -> Result<(), String> {
        self.native.zoom(scale_factor).map_err(|e| e.to_string())
    }
    pub fn url(&self) -> Result<String, String> {
        self.native.url().map_err(|e| e.to_string())
    }
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) -> Result<(), String> {
        if self.visible == visible {
            return Ok(());
        }
        if !visible {
            self.native.set_visible(false).map_err(|e| e.to_string())?;
            self.native.focus_parent().map_err(|e| e.to_string())?;
        }
        self.visible = visible;
        cx.notify();
        Ok(())
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn raw(&self) -> &wry::WebView {
        &self.native
    }
}
impl Focusable for WebView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Drop for WebView {
    fn drop(&mut self) {
        let _ = self.native.set_visible(false);
    }
}
impl Render for WebView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let native = self.native.clone();
        let bounds = self.bounds.clone();
        let attached_raw_handle = self.attached_raw_handle.clone();
        let corner_radius = self.corner_radius.clone();
        let error = self.error.clone();
        let visible = self.visible;
        let owner: Entity<Self> = cx.entity();
        let layout = canvas(
            move |area, window, cx| {
                if !visible {
                    return;
                }
                if let Ok(handle) = window.window_handle() {
                    let current_raw = handle.as_raw();
                    if attached_raw_handle.borrow().as_ref() != Some(&current_raw) {
                        match reparent_native(&native, current_raw) {
                            Ok(()) => {
                                *attached_raw_handle.borrow_mut() = Some(current_raw);
                                *bounds.borrow_mut() = None;
                            }
                            Err(problem) => {
                                let _ = native.set_visible(false);
                                let message = problem.to_string();
                                if error.borrow().as_ref() != Some(&message) {
                                    *error.borrow_mut() = Some(message);
                                    cx.notify(owner.entity_id());
                                }
                                return;
                            }
                        }
                    }
                }
                let clipped = area.intersect(&window.content_mask().bounds);
                let result = if clipped.size.width <= px(0.) || clipped.size.height <= px(0.) {
                    native.set_visible(false)
                } else {
                    let changed = bounds.borrow().as_ref() != Some(&clipped);
                    let result = if changed {
                        let res = native.set_bounds(wry::Rect {
                            position: wry::dpi::LogicalPosition::new(
                                f64::from(f32::from(clipped.origin.x)),
                                f64::from(f32::from(clipped.origin.y)),
                            )
                            .into(),
                            size: wry::dpi::LogicalSize::new(
                                f64::from(f32::from(clipped.size.width)),
                                f64::from(f32::from(clipped.size.height)),
                            )
                            .into(),
                        });
                        #[cfg(target_os = "windows")]
                        if res.is_ok() {
                            let radius = *corner_radius.borrow();
                            let scale = window.scale_factor();
                            let phys_w = (f32::from(clipped.size.width) * scale).round() as i32;
                            let phys_h = (f32::from(clipped.size.height) * scale).round() as i32;
                            let phys_r = (radius * scale).round() as i32;
                            apply_windows_rounded_region(&native, phys_w, phys_h, phys_r);
                        }
                        #[cfg(target_os = "macos")]
                        if res.is_ok() {
                            use wry::WebViewExtMacOS;
                            // WKWebView sits above GPUI's clip mask. AppKit uses logical points.
                            let view = native.webview();
                            let radius = f64::from(*corner_radius.borrow());
                            if radius > 0. && !view.wantsLayer() {
                                view.setWantsLayer(true);
                            }
                            if let Some(layer) = view.layer() {
                                layer.setCornerRadius(radius);
                                if radius > 0. {
                                    layer.setMasksToBounds(true);
                                }
                            }
                        }
                        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
                        let _ = &corner_radius;
                        res
                    } else {
                        Ok(())
                    };
                    result.and_then(|_| {
                        *bounds.borrow_mut() = Some(clipped);
                        native.set_visible(true)
                    })
                };
                if let Err(problem) = result {
                    let _ = native.set_visible(false);
                    let message = problem.to_string();
                    if error.borrow().as_ref() != Some(&message) {
                        *error.borrow_mut() = Some(message);
                        cx.notify(owner.entity_id());
                    }
                }
            },
            |_, _, _, _| {},
        )
        .size_full();
        let problem = self.error.borrow().clone();
        div()
            .size_full()
            .track_focus(&self.focus)
            .when_some(problem.clone(), |el, problem| {
                el.child(
                    div()
                        .p_3()
                        .text_color(rgb(0xd9342b))
                        .child(format!("WebView: {problem}")),
                )
            })
            .when(problem.is_none(), |el| el.child(layout))
    }
}

#[cfg(target_os = "windows")]
fn reparent_native(
    native: &wry::WebView,
    raw: wry::raw_window_handle::RawWindowHandle,
) -> wry::Result<()> {
    use wry::WebViewExtWindows;

    if let wry::raw_window_handle::RawWindowHandle::Win32(win32) = raw {
        native.reparent(win32.hwnd.get())?;
        unsafe {
            let _ = native.controller().NotifyParentWindowPositionChanged();
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn reparent_native(
    native: &wry::WebView,
    raw: wry::raw_window_handle::RawWindowHandle,
) -> wry::Result<()> {
    use wry::WebViewExtMacOS;

    if let wry::raw_window_handle::RawWindowHandle::AppKit(appkit) = raw {
        let ns_view: *mut std::ffi::c_void = appkit.ns_view.as_ptr();
        if !ns_view.is_null() {
            // SAFETY: `ns_view` comes from GPUI's live `Window::window_handle()`.
            // `-[NSView window]` returns the owning `NSWindow*` (or null if detached).
            unsafe {
                let ns_view_ref: &objc2_app_kit::NSView = &*(ns_view as *const objc2_app_kit::NSView);
                if let Some(ns_window) = ns_view_ref.window() {
                    native.reparent(objc2::rc::Retained::as_ptr(&ns_window) as *mut _)?;
                }
            }
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn reparent_native(
    _native: &wry::WebView,
    _raw: wry::raw_window_handle::RawWindowHandle,
) -> wry::Result<()> {
    Ok(())
}

#[cfg(target_os = "windows")]
fn apply_windows_rounded_region(native: &wry::WebView, width: i32, height: i32, radius: i32) {
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    use wry::WebViewExtWindows;

    if width <= 0 || height <= 0 {
        return;
    }
    let controller = native.controller();
    let mut hwnd = Default::default();
    if unsafe { controller.ParentWindow(&mut hwnd) }.is_err() || hwnd.0.is_null() {
        return;
    }
    unsafe {
        if radius > 0 {
            let diameter = radius.saturating_mul(2);
            let rgn = CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter);
            if !rgn.is_null() {
                // `SetWindowRgn` takes ownership of `rgn` on success.
                SetWindowRgn(hwnd.0, rgn, 1);
            }
        } else {
            SetWindowRgn(hwnd.0, std::ptr::null_mut(), 1);
        }
    }
}
