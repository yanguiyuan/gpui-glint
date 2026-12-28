mod actions_menu;
pub mod bridge;
mod dialogs;
mod harness;
pub mod model;
mod sessions;
pub mod storage;
mod topbar;

use actions_menu::ActionsMenuPopup;
use gpui::{
    AppContext, Context, Entity, SharedString, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Icon, IconButton, ResizableDivider, ShellRenderer,
    Switch, TextEntry, Toast, ToastHost, ToastKind, WorkspaceSlots, WorkspaceStatusBar,
};
use gpui_glint::theme::ThemePreset;
use model::{ProfileScope, ProxyMode, TweakPolicy, WebAppIcon, WebAppSpec, WebTweakSpec};
use std::collections::HashMap;
use std::path::PathBuf;

const SIDEBAR_MIN_WIDTH: f32 = 180.;
const SIDEBAR_MAX_WIDTH: f32 = 340.;
const MAX_KEEP_ALIVE_SESSIONS: usize = 6;

pub type SendToAgentHandler = std::rc::Rc<dyn Fn(String, String, &mut Window, &mut gpui::App)>;
pub type OpenPluginsHandler = std::rc::Rc<dyn Fn(&mut Window, &mut gpui::App)>;
pub type RightSidebarActiveHandler = std::rc::Rc<dyn Fn(bool, &mut gpui::App)>;

const RIGHT_SIDEBAR_MIN_WIDTH: f32 = 260.;
const RIGHT_SIDEBAR_MAX_WIDTH: f32 = 640.;

pub struct WebRightSidebar {
    pub id: String,
    pub title: String,
    pub app_ids: Vec<String>,
    pub url_patterns: Vec<String>,
    pub default_open: bool,
    pub width: f32,
    pub view: gpui::AnyView,
    pub on_active_changed: Option<RightSidebarActiveHandler>,
}

impl WebRightSidebar {
    pub fn matches(&self, app_id: &str, url: &str) -> bool {
        model::matches_app_or_url(&self.app_ids, &self.url_patterns, app_id, url)
    }
}

struct AddAppForm {
    name: Entity<TextEntry>,
    url: Entity<TextEntry>,
    proxy: Entity<TextEntry>,
    isolated_profile: bool,
    error: Option<String>,
}

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
struct WebSession {
    app_id: String,
    webview: Entity<gpui_glint::components::WebView>,
    current_url: String,
    applied_tweaks: Vec<WebTweakSpec>,
    applied_policy: TweakPolicy,
    last_used: u64,
    _ipc_task: Task<()>,
}

pub struct WebWorkspace {
    harness: harness::Harness,
    shell: Option<ShellRenderer>,
    theme: ThemePreset,
    config_path: PathBuf,
    profiles_dir: PathBuf,
    apps: Vec<WebAppSpec>,
    active_app_id: Option<String>,
    sidebar_width: f32,
    sidebar_visible: bool,
    sidebar_resize: Option<(gpui::Pixels, f32)>,
    right_sidebars: Vec<WebRightSidebar>,
    active_right_sidebar_id: Option<String>,
    right_sidebar_width: f32,
    right_sidebar_resize: Option<(gpui::Pixels, f32)>,
    right_sidebar_user_toggled: std::collections::HashSet<String>,
    tweaks: Vec<WebTweakSpec>,
    active_in_host: bool,
    occluded: bool,
    actions_menu_window: Option<gpui::WindowHandle<ActionsMenuPopup>>,
    add_dialog: Option<AddAppForm>,
    pending_remove_app_id: Option<String>,
    url_copied: bool,
    _url_copy_reset_task: Option<Task<()>>,
    send_to_agent: Option<SendToAgentHandler>,
    open_plugins: Option<OpenPluginsHandler>,
    pending_prompt: Option<(String, String)>,
    toasts: Entity<ToastHost>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    contexts: std::rc::Rc<
        std::cell::RefCell<HashMap<String, gpui_glint::components::wry::WebContext>>,
    >,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    sessions: Vec<WebSession>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    creating_app_id: Option<String>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    _create_task: Option<Task<()>>,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    use_counter: u64,
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    last_error: Option<String>,
}

impl WebWorkspace {
    pub fn hosted(shell: ShellRenderer, cx: &mut Context<Self>) -> Self {
        Self::new_with_paths(
            storage::default_config_path(),
            storage::default_profiles_dir(),
            Some(shell),
            cx,
        )
    }

    pub fn new_with_paths(
        config_path: PathBuf,
        profiles_dir: PathBuf,
        shell: Option<ShellRenderer>,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = storage::load_config(&config_path);
        let theme = ThemePreset::Moonstone;
        let toasts = cx.new(|_| ToastHost::new().theme(theme));
        cx.on_app_quit(|this, _| {
            this.harness = harness::Harness::default();
            async {}
        })
        .detach();
        Self {
            harness: harness::Harness::default(),
            shell,
            theme,
            config_path,
            profiles_dir,
            apps: saved.apps,
            active_app_id: saved.active_app_id,
            sidebar_width: saved
                .sidebar_width
                .unwrap_or(210.)
                .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH),
            sidebar_visible: saved.sidebar_visible,
            sidebar_resize: None,
            right_sidebars: Vec::new(),
            active_right_sidebar_id: None,
            right_sidebar_width: 380.,
            right_sidebar_resize: None,
            right_sidebar_user_toggled: std::collections::HashSet::new(),
            tweaks: Vec::new(),
            active_in_host: false,
            occluded: false,
            actions_menu_window: None,
            add_dialog: None,
            pending_remove_app_id: None,
            url_copied: false,
            _url_copy_reset_task: None,
            send_to_agent: None,
            open_plugins: None,
            pending_prompt: None,
            toasts,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            contexts: std::rc::Rc::new(std::cell::RefCell::new(HashMap::new())),
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            sessions: Vec::new(),
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            creating_app_id: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            _create_task: None,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            use_counter: 0,
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            last_error: None,
        }
    }

    pub fn host_theme(&self) -> ThemePreset {
        self.theme
    }

    pub fn set_host_theme(&mut self, theme: ThemePreset, cx: &mut Context<Self>) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        if let Some(key) = &self.harness.key {
            key.update(cx, |input, cx| input.set_theme(theme, cx));
        }
        self.toasts.update(cx, |host, cx| {
            host.set_theme(theme, cx);
        });
        if let Some(form) = &self.add_dialog {
            form.name.update(cx, |e, cx| e.set_theme(theme, cx));
            form.url.update(cx, |e, cx| e.set_theme(theme, cx));
            form.proxy.update(cx, |e, cx| e.set_theme(theme, cx));
        }
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            let script = bridge::js_set_theme(theme.is_dark());
            for session in &self.sessions {
                if session.applied_policy != TweakPolicy::Disabled {
                    let _ = session.webview.read(cx).evaluate_script(&script);
                }
            }
        }
        cx.notify();
    }

    pub fn set_send_to_agent(&mut self, handler: SendToAgentHandler) {
        self.send_to_agent = Some(handler);
    }

    pub fn set_open_plugins(&mut self, handler: OpenPluginsHandler) {
        self.open_plugins = Some(handler);
    }

    pub fn set_right_sidebars(
        &mut self,
        sidebars: Vec<WebRightSidebar>,
        cx: &mut Context<Self>,
    ) {
        let prev_active = self.active_right_sidebar_id.clone();
        self.right_sidebars = sidebars;
        if let Some(id) = &prev_active
            && !self.right_sidebars.iter().any(|s| &s.id == id)
        {
            self.active_right_sidebar_id = None;
        }
        self.apply_default_open_right_sidebar();
        self.sync_right_sidebar_active(cx);
        cx.notify();
    }

    fn current_url_for_active(&self) -> String {
        let active_app = self.active_app();
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            self.active_app_id
                .as_deref()
                .and_then(|id| self.sessions.iter().find(|s| s.app_id == id))
                .map(|s| s.current_url.clone())
                .or_else(|| active_app.map(|a| a.url.clone()))
                .unwrap_or_default()
        }
        #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
        {
            active_app.map(|a| a.url.clone()).unwrap_or_default()
        }
    }

    fn apply_default_open_right_sidebar(&mut self) {
        if self.active_right_sidebar_id.is_some() {
            return;
        }
        let Some(app_id) = self.active_app_id.as_deref() else {
            return;
        };
        let url = self.current_url_for_active();
        if let Some(panel) = self.right_sidebars.iter().find(|s| {
            s.default_open
                && !self.right_sidebar_user_toggled.contains(&s.id)
                && s.matches(app_id, &url)
        }) {
            self.active_right_sidebar_id = Some(panel.id.clone());
            self.right_sidebar_width = panel
                .width
                .clamp(RIGHT_SIDEBAR_MIN_WIDTH, RIGHT_SIDEBAR_MAX_WIDTH);
        }
    }

    fn toggle_right_sidebar(&mut self, id: String, cx: &mut Context<Self>) {
        self.right_sidebar_user_toggled.insert(id.clone());
        if self.active_right_sidebar_id.as_deref() == Some(id.as_str()) {
            self.active_right_sidebar_id = None;
        } else {
            if let Some(panel) = self.right_sidebars.iter().find(|s| s.id == id) {
                self.right_sidebar_width = panel
                    .width
                    .clamp(RIGHT_SIDEBAR_MIN_WIDTH, RIGHT_SIDEBAR_MAX_WIDTH);
            }
            self.active_right_sidebar_id = Some(id);
        }
        self.sync_right_sidebar_active(cx);
        cx.notify();
    }

    fn has_active_right_sidebar(&self) -> bool {
        if self.has_overlay() {
            return false;
        }
        let Some(active_app_id) = self.active_app_id.as_deref() else {
            return false;
        };
        let Some(panel_id) = self.active_right_sidebar_id.as_deref() else {
            return false;
        };
        let current_url = self.current_url_for_active();
        self.right_sidebars
            .iter()
            .any(|s| s.id == panel_id && s.matches(active_app_id, &current_url))
    }

    fn sync_right_sidebar_active(&self, cx: &mut Context<Self>) {
        let app_id = self.active_app_id.as_deref().unwrap_or("");
        let url = self.current_url_for_active();
        for panel in &self.right_sidebars {
            let is_active = self.active_in_host
                && self.active_right_sidebar_id.as_deref() == Some(panel.id.as_str())
                && !app_id.is_empty()
                && panel.matches(app_id, &url);
            if let Some(cb) = &panel.on_active_changed {
                let cb = cb.clone();
                cx.defer(move |cx| cb(is_active, cx));
            }
        }
    }

    /// Hide native child views when a global GPUI overlay (e.g. topbar menu) is open.
    pub fn set_host_occluded(&mut self, occluded: bool, cx: &mut Context<Self>) {
        if self.occluded == occluded {
            return;
        }
        self.occluded = occluded;
        self.sync_native_visibility(cx);
        cx.notify();
    }

    pub fn activate(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.set_host_active(true, cx);
    }

    pub fn set_host_active(&mut self, active: bool, cx: &mut Context<Self>) {
        self.active_in_host = active;
        if !active {
            self.close_actions_menu(cx);
        } else {
            self.apply_default_open_right_sidebar();
        }
        self.sync_right_sidebar_active(cx);
        self.sync_native_visibility(cx);
        cx.notify();
    }

    /// Must be called when the host switches away from `Route::Web`.
    pub fn deactivate(&mut self, _window: &Window, cx: &mut Context<Self>) {
        self.active_in_host = false;
        self.close_actions_menu(cx);
        self.sync_native_visibility(cx);
        cx.notify();
    }

    /// Switch to the requested (or currently active) WebApp and insert a prompt into its composer.
    /// Always copies to clipboard as a safety fallback when the site is in Disabled mode or still loading.
    pub fn receive_prompt(
        &mut self,
        app_id: Option<&str>,
        prompt: String,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt.clone()));
        if let Some(target_id) = app_id
            && self.apps.iter().any(|a| a.id == target_id)
        {
            self.select_app(target_id.to_owned(), cx);
        }
        let Some(active) = self.active_app().cloned() else {
            self.push_toast("已复制到剪贴板，请先选择一个 AI 网页", ToastKind::Info, cx);
            return;
        };
        if active.tweak_policy == TweakPolicy::Disabled {
            self.push_toast(
                "当前站点处于纯净模式，已复制到剪贴板，请 Ctrl+V 粘贴",
                ToastKind::Info,
                cx,
            );
            return;
        }
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(session) = self.sessions.iter().find(|s| s.app_id == active.id) {
            let _ = session
                .webview
                .read(cx)
                .evaluate_script(&bridge::js_insert_prompt(&prompt));
            return;
        }
        self.pending_prompt = Some((active.id, prompt));
        self.push_toast(
            "正在打开网页并准备填入，内容也已复制到剪贴板",
            ToastKind::Info,
            cx,
        );
        cx.notify();
    }

    /// Sync plugin-provided `web.tweak` specs and hot-apply diffs to live WebView sessions.
    pub fn sync_managed_tweaks(&mut self, tweaks: Vec<WebTweakSpec>, cx: &mut Context<Self>) {
        if self.tweaks == tweaks {
            return;
        }
        self.tweaks = tweaks;
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        self.reapply_tweaks_to_live_sessions(cx);
        cx.notify();
    }

    fn persist_config(&self) {
        let saved = storage::SavedWebWorkspace {
            apps: self.apps.clone(),
            harness_preset_added: true,
            active_app_id: self.active_app_id.clone(),
            sidebar_width: Some(self.sidebar_width),
            sidebar_visible: self.sidebar_visible,
        };
        let _ = storage::save_config(&self.config_path, &saved);
    }

    fn push_toast(&self, msg: impl Into<String>, kind: ToastKind, cx: &mut Context<Self>) {
        let msg = msg.into();
        self.toasts.update(cx, |host, cx| {
            host.push(Toast::new(msg).kind(kind), cx);
        });
    }

    fn active_app(&self) -> Option<&WebAppSpec> {
        let id = self.active_app_id.as_deref()?;
        self.apps.iter().find(|app| app.id == id)
    }

    fn matching_tweaks(&self, app_id: &str, url: &str) -> Vec<WebTweakSpec> {
        self.tweaks
            .iter()
            .filter(|t| t.matches(app_id, url))
            .cloned()
            .collect()
    }

    fn has_overlay(&self) -> bool {
        self.occluded || self.add_dialog.is_some() || self.pending_remove_app_id.is_some()
    }


    fn render_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        if self.active_app_id.as_deref() == Some(harness::ID)
            && (self.harness.login_url.is_none()
                || !cfg!(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))
        {
            self.sync_native_visibility(cx);
            return self.harness_panel(cx);
        }
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            if self.active_in_host && !self.has_overlay() {
                self.schedule_active_session(window, cx);
            }
            self.sync_native_visibility(cx);

            if let Some(err) = &self.last_error {
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(tokens.surface))
                    .p_6()
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(tokens.danger))
                            .child(SharedString::from(err.clone())),
                    )
                    .into_any_element();
            }

            if self.has_overlay() {
                let name = self
                    .active_app()
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "网页".into());
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(tokens.surface))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(rgb(tokens.text_muted))
                            .child(format!("{name} 已暂时隐藏以显示浮层，关闭后自动恢复")),
                    )
                    .into_any_element();
            }

            if let Some(active_id) = self.active_app_id.as_deref()
                && let Some(session) = self.sessions.iter().find(|s| s.app_id == active_id)
            {
                let webview_box = div()
                    .size_full()
                    .p(px(1.))
                    .rounded(px(10.))
                    .bg(rgb(tokens.surface))
                    .child(session.webview.clone());
                let current_url = session.current_url.clone();
                if let Some(panel) = self.active_right_sidebar_id.as_deref().and_then(|id| {
                    self.right_sidebars
                        .iter()
                        .find(|s| s.id == id && s.matches(active_id, &current_url))
                }) {
                    let is_islands = self.theme.is_jetbrains_islands();
                    let palette = self.theme.palette();
                    let right_resize = ResizableDivider::horizontal("web-right-sidebar-resize")
                        .theme(self.theme)
                        .overlay(is_islands)
                        .thickness(if is_islands { 6. } else { 5. })
                        .dragging(self.right_sidebar_resize.is_some())
                        .on_drag_start(cx.listener(
                            |this, event: &gpui::MouseDownEvent, _, cx| {
                                this.right_sidebar_resize =
                                    Some((event.position.x, this.right_sidebar_width));
                                cx.stop_propagation();
                            },
                        ));
                    let left_pane = div()
                        .relative()
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .when(is_islands, |el| {
                            el.rounded(px(10.))
                                .bg(rgb(palette.workspace))
                                .border_1()
                                .border_color(gpui::rgba(self.theme.glass_line()))
                        })
                        .child(webview_box)
                        .when(is_islands, |el| {
                            el.child(gpui_glint::components::island_corners(self.theme))
                        });
                    let right_pane = div()
                        .relative()
                        .w(px(self.right_sidebar_width))
                        .h_full()
                        .min_h_0()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .when(is_islands, |el| {
                            el.rounded(px(10.))
                                .bg(rgb(palette.workspace))
                                .border_1()
                                .border_color(gpui::rgba(self.theme.glass_line()))
                        })
                        .child(panel.view.clone())
                        .when(is_islands, |el| {
                            el.child(gpui_glint::components::island_corners(self.theme))
                        });
                    return div()
                        .size_full()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .flex()
                        .child(left_pane)
                        .child(right_resize)
                        .child(right_pane)
                        .into_any_element();
                }
                return webview_box.into_any_element();
            }

            if self.creating_app_id.is_some() {
                let name = self
                    .active_app()
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| "网页".into());
                return div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(tokens.surface))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(tokens.text_muted))
                            .child(format!("正在初始化 {name}...")),
                    )
                    .into_any_element();
            }

            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(tokens.surface))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(tokens.text_muted))
                        .child("请选择或添加一个 Web 应用"),
                )
                .into_any_element()
        }

        #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
        {
            let _ = (window, cx);
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(tokens.surface))
                .p_6()
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(tokens.text_muted))
                        .child("内嵌网页需要启用 webview 特性并在 Windows / macOS 上运行"),
                )
                .into_any_element()
        }
    }
    fn render_status_bar(&self) -> WorkspaceStatusBar {
        let active_app = self.active_app();
        let left = if let Some(app) = active_app {
            let profile_label = match &app.profile {
                ProfileScope::Shared => "共享会话",
                ProfileScope::Isolated(_) => "独立会话",
            };
            let host = app.host().unwrap_or_else(|| app.url.clone());
            format!("{} · {} · {}", app.name, host, profile_label)
        } else {
            "AI 网页 · 未选择站点".to_owned()
        };

        let live_count = {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            {
                self.sessions.len()
            }
            #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
            {
                0usize
            }
        };
        let policy_label = active_app
            .map(|a| a.tweak_policy.label())
            .unwrap_or("仅样式");
        let tweak_count = active_app
            .map(|a| self.matching_tweaks(&a.id, &a.url).len())
            .unwrap_or(0);
        let right = format!(
            "{policy_label} · {tweak_count} 个微调 · {live_count}/{MAX_KEEP_ALIVE_SESSIONS} 保活"
        );
        WorkspaceStatusBar::text(left, right)
    }
}

impl Render for WebWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let content = self.render_content(window, cx);
        let status_bar = self.render_status_bar();
        let resize_handle = ResizableDivider::horizontal("web-sidebar-resize")
            .theme(self.theme)
            .dragging(self.sidebar_resize.is_some())
            .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                this.sidebar_resize = Some((event.position.x, this.sidebar_width));
                cx.stop_propagation();
            }))
            .into_any_element();

        let root = if let Some(shell) = self.shell.clone() {
            let topbar = self.render_topbar(cx);
            shell(WorkspaceSlots {
                topbar,
                sidebar,
                content,
                status_bar: Some(status_bar),
                sidebar_width: self.sidebar_width,
                sidebar_visible: self.sidebar_visible,
                sidebar_resize_handle: Some(resize_handle),
                content_manages_islands: self.theme.is_jetbrains_islands()
                    && self.has_active_right_sidebar(),
                theme: self.theme,
            })
        } else {
            let row = div()
                .size_full()
                .flex()
                .when(self.sidebar_visible, |row| {
                    row.child(div().w(px(self.sidebar_width)).h_full().child(sidebar))
                        .child(resize_handle)
                })
                .child(div().flex_1().min_w_0().h_full().child(content));
            status_bar.below(row, self.theme).into_any_element()
        };

        let dialog = self.render_add_dialog(cx);
        let remove_dialog = self.render_remove_dialog(cx);
        div()
            .size_full()
            .relative()
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some((start_x, start_w)) = this.sidebar_resize {
                    let delta: f32 = (event.position.x - start_x).into();
                    this.sidebar_width =
                        (start_w + delta).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
                if let Some((start_x, start_w)) = this.right_sidebar_resize {
                    let delta: f32 = (start_x - event.position.x).into();
                    this.right_sidebar_width =
                        (start_w + delta).clamp(RIGHT_SIDEBAR_MIN_WIDTH, RIGHT_SIDEBAR_MAX_WIDTH);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    if this.sidebar_resize.take().is_some() {
                        this.persist_config();
                    }
                    this.right_sidebar_resize = None;
                }),
            )
            .child(root)
            .when_some(dialog, |el, dialog| el.child(dialog))
            .when_some(remove_dialog, |el, dialog| el.child(dialog))
            .child(self.toasts.clone())
    }
}
