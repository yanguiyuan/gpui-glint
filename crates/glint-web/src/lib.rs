pub mod bridge;
mod harness;
pub mod model;
pub mod storage;

use gpui::{
    AppContext, Context, Entity, SharedString, Task, Window, div, prelude::*, px, rgb,
};
use gpui_glint::components::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, IconButton, ResizableDivider, ShellRenderer,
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

    fn sync_native_visibility(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            let can_show = self.active_in_host && !self.has_overlay();
            let active_id = self.active_app_id.as_deref();
            for session in &self.sessions {
                let show = can_show && active_id == Some(session.app_id.as_str());
                let _ = session
                    .webview
                    .update(cx, |view, cx| view.set_visible(show, cx));
            }
        }
        #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
        let _ = cx;
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    fn reapply_tweaks_to_live_sessions(&mut self, cx: &mut Context<Self>) {
        for session in &mut self.sessions {
            let policy = self
                .apps
                .iter()
                .find(|a| a.id == session.app_id)
                .map(|a| a.tweak_policy)
                .unwrap_or(TweakPolicy::StyleOnly);
            if policy == TweakPolicy::Disabled || session.applied_policy == TweakPolicy::Disabled {
                continue;
            }
            let next: Vec<WebTweakSpec> = self
                .tweaks
                .iter()
                .filter(|t| t.matches(&session.app_id, &session.current_url))
                .cloned()
                .collect();
            let policy_changed = session.applied_policy != policy;
            if !policy_changed && next == session.applied_tweaks {
                continue;
            }
            let view = session.webview.read(cx);
            for old in &session.applied_tweaks {
                let key = old.runtime_key();
                if !next.iter().any(|n| n.runtime_key() == key) {
                    let _ = view.evaluate_script(&bridge::js_remove_tweak(&key));
                }
            }
            for tweak in &next {
                let key = tweak.runtime_key();
                let unchanged = !policy_changed
                    && session
                        .applied_tweaks
                        .iter()
                        .find(|old| old.runtime_key() == key)
                        .is_some_and(|old| old == tweak);
                if !unchanged {
                    let script_ok =
                        policy.allows_script() && tweak.allows_script_on(&session.current_url);
                    let _ = view.evaluate_script(&bridge::js_apply_tweak(tweak, script_ok));
                }
            }
            session.applied_tweaks = next;
            session.applied_policy = policy;
        }
    }

    /// Schedule native WebView creation on a deferred main-thread task so `wry`'s
    /// Windows WebView2 `wait_with_pump` runs with zero GPUI `App`/`Window`/`Entity`
    /// borrows held (preventing re-entrant `WndProc` `BorrowMutError` crashes).
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    fn schedule_active_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut app) = self.active_app().cloned() else {
            return;
        };
        if app.id == harness::ID {
            app = WebAppSpec::deepseek_harness();
            let Some(url) = self.harness.public_url() else { return };
            app.url = url.to_owned();
        }
        if let Some(pos) = self.sessions.iter().position(|s| s.app_id == app.id) {
            self.use_counter += 1;
            self.sessions[pos].last_used = self.use_counter;
            return;
        }
        if self.creating_app_id.is_some() {
            return;
        }

        // Evict least-recently-used session if pool is full.
        if self.sessions.len() >= MAX_KEEP_ALIVE_SESSIONS
            && let Some((evict_idx, _)) = self
                .sessions
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.last_used)
        {
            let evicted = self.sessions.remove(evict_idx);
            let _ = evicted
                .webview
                .update(cx, |v, cx| v.set_visible(false, cx));
        }

        let raw_handle = match gpui_glint::components::wry::raw_window_handle::HasWindowHandle::window_handle(&*window) {
            Ok(h) => h.as_raw(),
            Err(err) => {
                self.last_error = Some(format!("获取窗口句柄失败：{err}"));
                return;
            }
        };

        let policy = app.tweak_policy;
        let matching = if policy == TweakPolicy::Disabled {
            Vec::new()
        } else {
            self.matching_tweaks(&app.id, &app.url)
        };
        let is_dark = self.theme.is_dark();
        let profiles_dir = self.profiles_dir.clone();
        let contexts = self.contexts.clone();
        let weak = cx.entity().downgrade();
        let app_id = app.id.clone();

        let login_url = if app.id == harness::ID { self.harness.login_url.clone() } else { None };
        self.creating_app_id = Some(app_id.clone());
        self.last_error = None;

        let create_task = window.spawn(cx, async move |cx| {
            let custom_ua = app
                .user_agent
                .clone()
                .filter(|s| !s.trim().is_empty());

            let profile_key = app.profile.dir_key(&app.id);
            let context_key = match &app.proxy {
                ProxyMode::System => profile_key,
                ProxyMode::Custom(url) => {
                    format!("{profile_key}__proxy_{:08x}", fnv1a_32(url.trim()))
                }
            };
            let data_dir = profiles_dir.join(&context_key);
            let _ = std::fs::create_dir_all(&data_dir);

            let (ipc_tx, ipc_rx) = async_channel::bounded::<bridge::IpcMessage>(64);
            let popup_app = app.clone();
            let ipc_app = app.clone();
            let popup_tx = ipc_tx.clone();

            // Runs on the main UI thread OUTSIDE any GPUI `App`/`Window`/`Entity` borrow,
            // so WebView2's nested Win32 message pump cannot trigger re-entrant borrow panics.
            let build_result = {
                let mut ctx_map = contexts.borrow_mut();
                let web_context = ctx_map
                    .entry(context_key)
                    .or_insert_with(|| gpui_glint::components::wry::WebContext::new(Some(data_dir)));

                let mut builder =
                    gpui_glint::components::wry::WebViewBuilder::new_with_web_context(web_context)
                        .with_url(login_url.as_deref().unwrap_or(&app.url))
                        .with_new_window_req_handler(move |url, _features| {
                            if popup_app.allows_in_app_popup(&url) {
                                gpui_glint::components::wry::NewWindowResponse::Allow
                            } else {
                                let _ =
                                    popup_tx.try_send(bridge::IpcMessage::OpenExternal { url });
                                gpui_glint::components::wry::NewWindowResponse::Deny
                            }
                        });

                if let Some(ua) = custom_ua.as_deref() {
                    builder = builder.with_user_agent(ua);
                }

                if policy != TweakPolicy::Disabled {
                    builder = builder
                        .with_initialization_script(bridge::HOST_RUNTIME_JS)
                        .with_initialization_script(&bridge::js_set_theme(is_dark));
                    for tweak in &matching {
                        let script_ok =
                            policy.allows_script() && tweak.allows_script_on(&app.url);
                        builder = builder.with_initialization_script(&bridge::js_apply_tweak(
                            tweak, script_ok,
                        ));
                    }
                    builder = builder.with_ipc_handler(move |request| {
                            let origin = request.uri().to_string();
                            if !ipc_app.allows_in_app_popup(&origin) {
                                return;
                            }
                            if request.body().len() <= 256 * 1024
                                && let Ok(msg) =
                                    serde_json::from_str::<bridge::IpcMessage>(request.body())
                            {
                                let _ = ipc_tx.try_send(msg);
                            }
                        });
                }

                if let ProxyMode::Custom(ref proxy_url) = app.proxy
                    && let Some(proxy_cfg) = parse_proxy_config(proxy_url)
                {
                    builder = builder.with_proxy_config(proxy_cfg);
                }

                builder
                    .with_visible(false)
                    .build_as_child(&OwnedWindowHandle(raw_handle))
                    .map_err(|e| e.to_string())
            };

            let _ = weak.update_in(cx, |this, window, cx| {
                this.creating_app_id = None;
                this._create_task = None;
                match build_result {
                    Ok(native) => {
                        let webview = cx.new(|cx| {
                            gpui_glint::components::WebView::from_native_in_window(
                                native,
                                raw_handle,
                                cx,
                            )
                            .with_corner_radius(9.)
                        });
                        let weak_ipc = cx.entity().downgrade();
                        let app_id_for_task = app.id.clone();
                        let ipc_task = window.spawn(cx, async move |cx| {
                            while let Ok(msg) = ipc_rx.recv().await {
                                let app_id = app_id_for_task.clone();
                                let _ = weak_ipc.update_in(cx, |this, window, cx| {
                                    this.handle_ipc_message(&app_id, msg, window, cx);
                                });
                            }
                        });
                        this.use_counter += 1;
                        this.sessions.push(WebSession {
                            app_id: app.id.clone(),
                            webview,
                            current_url: app.url.clone(),
                            applied_tweaks: matching,
                            applied_policy: policy,
                            last_used: this.use_counter,
                            _ipc_task: ipc_task,
                        });
                        this.last_error = None;
                        if let Some((target_id, prompt)) = this.pending_prompt.clone()
                            && target_id == app.id
                            && policy != TweakPolicy::Disabled
                        {
                            this.pending_prompt = None;
                            let weak_prompt = cx.entity().downgrade();
                            window
                                .spawn(cx, async move |cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_millis(1600))
                                        .await;
                                    let _ = weak_prompt.update(cx, |this, cx| {
                                        if let Some(session) =
                                            this.sessions.iter().find(|s| s.app_id == target_id)
                                        {
                                            let _ = session
                                                .webview
                                                .read(cx)
                                                .evaluate_script(&bridge::js_insert_prompt(&prompt));
                                        }
                                    });
                                })
                                .detach();
                        }
                    }
                    Err(err) => {
                        this.last_error = Some(format!("创建 WebView 失败：{err}"));
                    }
                }
                this.sync_native_visibility(cx);
                cx.notify();
            });
        });
        self._create_task = Some(create_task);
    }

    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    fn handle_ipc_message(
        &mut self,
        app_id: &str,
        msg: bridge::IpcMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match msg {
            bridge::IpcMessage::SendToAgent { title, content } => {
                if let Some(handler) = self.send_to_agent.clone() {
                    let title = title.unwrap_or_else(|| "Web 摘录".to_owned());
                    // Defer so `Entity<WebWorkspace>` finishes its mutable update before
                    // `Workbench::dispatch` calls `web.deactivate(window, cx)`.
                    window.defer(cx, move |window, cx| {
                        handler(title, content, window, cx);
                    });
                } else {
                    self.push_toast("未连接 Agent 工作区", ToastKind::Info, cx);
                }
            }
            bridge::IpcMessage::OpenExternal { url } => {
                if url.starts_with("http://") || url.starts_with("https://") {
                    cx.open_url(&url);
                }
            }
            bridge::IpcMessage::Toast { message, kind } => {
                let kind = match kind.as_deref() {
                    Some("error") => ToastKind::Error,
                    Some("success") => ToastKind::Success,
                    _ => ToastKind::Info,
                };
                self.push_toast(message, kind, cx);
            }
            bridge::IpcMessage::UrlChanged { url, .. } => {
                if let Some(session) = self.sessions.iter_mut().find(|s| s.app_id == app_id) {
                    session.current_url = url;
                }
                self.reapply_tweaks_to_live_sessions(cx);
                cx.notify();
            }
        }
    }

    fn select_app(&mut self, app_id: String, cx: &mut Context<Self>) {
        if self.active_app_id.as_deref() == Some(app_id.as_str()) {
            return;
        }
        self.close_actions_menu(cx);
        self.active_app_id = Some(app_id);
        self.apply_default_open_right_sidebar();
        self.sync_right_sidebar_active(cx);
        self.persist_config();
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn set_active_tweak_policy(&mut self, next: TweakPolicy, cx: &mut Context<Self>) {
        let Some(active_id) = self.active_app_id.clone() else {
            return;
        };
        let Some(app) = self.apps.iter_mut().find(|a| a.id == active_id) else {
            return;
        };
        let prev = app.tweak_policy;
        if prev == next {
            return;
        }
        app.tweak_policy = next;
        self.persist_config();

        let entering_or_leaving_pure =
            prev == TweakPolicy::Disabled || next == TweakPolicy::Disabled;
        if entering_or_leaving_pure {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            if let Some(pos) = self.sessions.iter().position(|s| s.app_id == active_id) {
                let removed = self.sessions.remove(pos);
                let _ = removed
                    .webview
                    .update(cx, |v, cx| v.set_visible(false, cx));
            }
            self.push_toast(
                format!("已切换为「{}」，正在重新挂载视图", next.label()),
                ToastKind::Info,
                cx,
            );
        } else {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            self.reapply_tweaks_to_live_sessions(cx);
            self.push_toast(
                format!("已切换为「{}」", next.label()),
                ToastKind::Info,
                cx,
            );
        }
        cx.notify();
    }

    fn close_session(&mut self, app_id: &str, cx: &mut Context<Self>) {
        if app_id == harness::ID {
            self.stop_harness(cx);
            return;
        }
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        {
            if let Some(pos) = self.sessions.iter().position(|s| s.app_id == app_id) {
                let removed = self.sessions.remove(pos);
                let _ = removed
                    .webview
                    .update(cx, |v, cx| v.set_visible(false, cx));
                if self.active_app_id.as_deref() == Some(app_id) {
                    self.active_app_id = self.sessions.last().map(|s| s.app_id.clone());
                    self.persist_config();
                }
                let name = self
                    .apps
                    .iter()
                    .find(|a| a.id == app_id)
                    .map(|a| a.name.as_str())
                    .unwrap_or("网页");
                self.push_toast(format!("已关闭「{name}」会话并释放内存"), ToastKind::Info, cx);
                self.sync_native_visibility(cx);
            }
        }
        #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
        let _ = app_id;
        cx.notify();
    }

    fn reset_active_session(&mut self, cx: &mut Context<Self>) {
        if let Some(active_id) = self.active_app_id.clone() {
            self.close_session(&active_id, cx);
        }
    }

    fn copy_url(&mut self, url: String, cx: &mut Context<Self>) {
        if url.is_empty() {
            return;
        }
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(url));
        self.url_copied = true;
        self._url_copy_reset_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1500))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.url_copied = false;
                this._url_copy_reset_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn open_remove_dialog(&mut self, app_id: String, cx: &mut Context<Self>) {
        if !self.apps.iter().any(|a| a.id == app_id) {
            return;
        }
        self.close_actions_menu(cx);
        self.pending_remove_app_id = Some(app_id);
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn close_remove_dialog(&mut self, cx: &mut Context<Self>) {
        self.pending_remove_app_id = None;
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn confirm_remove_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(app_id) = self.pending_remove_app_id.take() else {
            return;
        };
        self.remove_app(&app_id, cx);
    }

    fn remove_app(&mut self, app_id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.apps.iter().position(|a| a.id == app_id) else {
            return;
        };
        if app_id == harness::ID {
            self.stop_harness(cx);
        }
        let removed_name = self.apps[pos].name.clone();
        self.apps.remove(pos);
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(spos) = self.sessions.iter().position(|s| s.app_id == app_id) {
            let removed = self.sessions.remove(spos);
            let _ = removed
                .webview
                .update(cx, |v, cx| v.set_visible(false, cx));
        }
        if self.active_app_id.as_deref() == Some(app_id) {
            self.active_app_id = self.apps.first().map(|a| a.id.clone());
        }
        self.persist_config();
        self.sync_native_visibility(cx);
        self.push_toast(format!("已移除「{removed_name}」"), ToastKind::Info, cx);
        cx.notify();
    }

    fn open_add_dialog(&mut self, cx: &mut Context<Self>) {
        self.close_actions_menu(cx);
        let theme = self.theme;
        let name = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "例如：Claude / Perplexity / 内部文档", "");
            e.set_theme(theme, cx);
            e
        });
        let url = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "https://...", "");
            e.set_theme(theme, cx);
            e
        });
        let proxy = cx.new(|cx| {
            let mut e = TextEntry::new(cx, "留空跟随系统代理，如 http://127.0.0.1:7890", "");
            e.set_theme(theme, cx);
            e
        });
        self.add_dialog = Some(AddAppForm {
            name,
            url,
            proxy,
            isolated_profile: true,
            error: None,
        });
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn close_add_dialog(&mut self, cx: &mut Context<Self>) {
        self.add_dialog = None;
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn submit_add_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(form) = self.add_dialog.as_ref() else {
            return;
        };
        let name = form.name.read(cx).value().trim().to_owned();
        let raw_url = form.url.read(cx).value().trim().to_owned();
        let raw_proxy = form.proxy.read(cx).value().trim().to_owned();
        let isolated = form.isolated_profile;

        if name.is_empty() {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("请输入应用名称".into());
            }
            cx.notify();
            return;
        }
        let url = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            raw_url
        } else if !raw_url.is_empty() {
            format!("https://{raw_url}")
        } else {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("请输入有效的 HTTP/HTTPS 地址".into());
            }
            cx.notify();
            return;
        };
        let Some(host) = model::extract_host(&url) else {
            if let Some(f) = self.add_dialog.as_mut() {
                f.error = Some("无法解析网址域名，请检查格式".into());
            }
            cx.notify();
            return;
        };
        let id = format!("web-{}", uuid::Uuid::new_v4().simple());
        let profile = if isolated {
            ProfileScope::Isolated(model::sanitize_key(&name))
        } else {
            ProfileScope::Shared
        };
        let proxy = if raw_proxy.is_empty() {
            ProxyMode::System
        } else {
            ProxyMode::Custom(raw_proxy)
        };
        let spec = WebAppSpec {
            id: id.clone(),
            name,
            url,
            icon: WebAppIcon::Globe,
            profile,
            auth_domains: vec![host, "accounts.google.com".into()],
            user_agent: None,
            proxy,
            tweak_policy: TweakPolicy::StyleOnly,
            keep_alive: true,
            builtin: false,
        };
        self.apps.push(spec);
        self.active_app_id = Some(id);
        self.add_dialog = None;
        self.persist_config();
        self.sync_native_visibility(cx);
        cx.notify();
    }

    fn invoke_plugin_action(&mut self, key: &str, action_id: &str, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(id) = self.active_app_id.as_deref()
            && let Some(session) = self.sessions.iter().find(|s| s.app_id == id)
        {
            let _ = session
                .webview
                .read(cx)
                .evaluate_script(&bridge::js_invoke_action(key, action_id));
        }
        let _ = (key, action_id, cx);
    }

    fn extract_selection_to_agent(&mut self, cx: &mut Context<Self>) {
        #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
        if let Some(id) = self.active_app_id.as_deref()
            && let Some(session) = self.sessions.iter().find(|s| s.app_id == id)
        {
            let _ = session
                .webview
                .read(cx)
                .evaluate_script(bridge::js_extract_selection());
        }
        let _ = cx;
    }

    fn close_actions_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.actions_menu_window.take() {
            let _ = handle.update(cx, |_, win, _| {
                win.remove_window();
            });
        }
    }

    fn toggle_actions_menu(
        &mut self,
        click_pos: gpui::Point<gpui::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.actions_menu_window.is_some() {
            self.close_actions_menu(cx);
            cx.notify();
            return;
        }
        let Some(active_app) = self.active_app().cloned() else {
            return;
        };
        let current_url = {
            #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
            {
                self.sessions
                    .iter()
                    .find(|s| s.app_id == active_app.id)
                    .map(|s| s.current_url.clone())
                    .unwrap_or_else(|| active_app.url.clone())
            }
            #[cfg(not(all(feature = "webview", any(target_os = "macos", target_os = "windows"))))]
            {
                active_app.url.clone()
            }
        };
        let active_policy = active_app.tweak_policy;
        let mut plugin_actions = Vec::new();
        if active_policy == TweakPolicy::Full {
            for tweak in self.matching_tweaks(&active_app.id, &current_url) {
                if !tweak.allows_script_on(&current_url) {
                    continue;
                }
                let runtime_key = tweak.runtime_key();
                for action in tweak.toolbar_actions {
                    let icon = action
                        .icon
                        .as_deref()
                        .map(WebAppIcon::from_name)
                        .unwrap_or(WebAppIcon::Wand)
                        .to_icon();
                    plugin_actions.push((runtime_key.clone(), action.id, action.title, icon));
                }
            }
        }
        let can_send_to_agent =
            self.send_to_agent.is_some() && active_policy != TweakPolicy::Disabled;

        let mut height: f32 = 24.0;
        if !plugin_actions.is_empty() {
            height += 24.0 + (plugin_actions.len() as f32) * 32.0 + 11.0;
        }
        if can_send_to_agent {
            height += 32.0 + 11.0;
        }
        // Policy header + 3 policy rows
        height += 24.0 + 3.0 * 32.0;

        let popup_w = px(236.);
        let popup_h = px(height);
        let win_bounds = window.bounds();
        let min_x = win_bounds.origin.x + px(8.);
        let max_x = (win_bounds.origin.x + win_bounds.size.width - popup_w - px(12.)).max(min_x);
        let popup_x = (win_bounds.origin.x + click_pos.x - popup_w + px(36.)).clamp(min_x, max_x);
        let popup_y = win_bounds.origin.y + px(42.);

        let theme = self.theme;
        let parent = cx.entity().downgrade();
        let options = gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                gpui::point(popup_x, popup_y),
                gpui::size(popup_w, popup_h),
            ))),
            titlebar: None,
            focus: true,
            show: true,
            kind: gpui::WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            window_decorations: Some(gpui::WindowDecorations::Client),
            window_background: gpui::WindowBackgroundAppearance::Opaque,
            ..Default::default()
        };

        if let Ok(handle) = cx.open_window(options, move |popup_window, cx| {
            let parent_for_close = parent.clone();
            cx.new(|cx| {
                let focus_handle = cx.focus_handle();
                popup_window.focus(&focus_handle, cx);
                let activation_sub = cx.observe_window_activation(popup_window, move |_, win, cx| {
                    if !win.is_window_active() {
                        let _ = parent_for_close.update(cx, |ws, cx| {
                            ws.actions_menu_window = None;
                            cx.notify();
                        });
                        win.remove_window();
                    }
                });
                ActionsMenuPopup {
                    theme,
                    focus_handle,
                    plugin_actions,
                    can_send_to_agent,
                    active_policy,
                    parent,
                    _activation_sub: activation_sub,
                }
            })
        }) {
            self.actions_menu_window = Some(handle);
            cx.notify();
        }
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        let active_app = self.active_app();
        let current_url = {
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
        };

        let current_url = if active_app.is_some_and(|app| app.id == harness::ID) {
            self.harness.public_url().unwrap_or("本机服务").to_owned()
        } else { current_url };
        let active_policy = active_app
            .map(|a| a.tweak_policy)
            .unwrap_or(TweakPolicy::StyleOnly);
        let active_tweaks: Vec<WebTweakSpec> = if active_policy == TweakPolicy::Full {
            active_app
                .map(|app| {
                    self.matching_tweaks(&app.id, &current_url)
                        .into_iter()
                        .filter(|t| t.allows_script_on(&current_url))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut bar = div()
            .size_full()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .child(
                IconButton::new(Icon::Sidebar, "切换侧边栏")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar_visible = !this.sidebar_visible;
                        this.persist_config();
                        cx.notify();
                    })),
            )
            .child(
                IconButton::new(Icon::ArrowLeft, "后退")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session
                                .webview
                                .read(cx)
                                .evaluate_script(bridge::js_history_back());
                        }
                        let _ = (this, cx);
                    })),
            )
            .child(
                IconButton::new(Icon::ChevronRight, "前进")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session
                                .webview
                                .read(cx)
                                .evaluate_script(bridge::js_history_forward());
                        }
                        let _ = (this, cx);
                    })),
            )
            .child(
                IconButton::new(Icon::Refresh, "刷新页面")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        #[cfg(all(
                            feature = "webview",
                            any(target_os = "macos", target_os = "windows")
                        ))]
                        if let Some(id) = this.active_app_id.as_deref()
                            && let Some(session) = this.sessions.iter().find(|s| s.app_id == id)
                        {
                            let _ = session.webview.update(cx, |v, cx| v.reload(cx));
                        }
                        let _ = (this, cx);
                    })),
            )
            .child({
                let can_copy_url = !current_url.is_empty() && current_url != "本机服务";
                let copy_url_value = current_url.clone();
                let url_copied = self.url_copied;
                div()
                    .id("web-topbar-url")
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .pl_2p5()
                    .pr_1p5()
                    .rounded(px(6.))
                    .bg(rgb(tokens.surface_subtle))
                    .border_1()
                    .border_color(rgb(tokens.border_subtle))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .when(can_copy_url, |el| {
                        el.cursor_pointer()
                            .hover(|s| {
                                s.bg(rgb(tokens.surface_hover))
                                    .border_color(rgb(tokens.border))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.copy_url(copy_url_value.clone(), cx);
                            }))
                    })
                    .child(
                        Icon::Globe
                            .render(12.)
                            .text_color(rgb(tokens.text_muted)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(rgb(tokens.text_muted))
                            .child(SharedString::from(current_url.clone())),
                    )
                    .when(can_copy_url, |el| {
                        el.child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_1()
                                .py_0p5()
                                .rounded(px(4.))
                                .text_size(px(11.))
                                .text_color(rgb(if url_copied {
                                    tokens.success
                                } else {
                                    tokens.text_muted
                                }))
                                .child(
                                    (if url_copied { Icon::Check } else { Icon::Copy })
                                        .render(12.)
                                        .text_color(rgb(if url_copied {
                                            tokens.success
                                        } else {
                                            tokens.text_muted
                                        })),
                                )
                                .when(url_copied, |badge| badge.child("已复制")),
                        )
                    })
            });

        // Collapse plugin toolbar actions, send-to-agent, and tweak policy into one dropdown
        // so the topbar stays compact regardless of how many plugins are installed.
        if active_app.is_some_and(|app| app.id == harness::ID) {
            if self.harness.login_url.is_none() {
                return bar.into_any_element();
            }
            bar = bar.child(
                Button::new("停止服务")
                    .kind(ButtonKind::Plain)
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| this.stop_harness(cx))),
            );
        } else if active_app.is_some() {
            let plugin_action_count: usize = active_tweaks
                .iter()
                .map(|t| t.toolbar_actions.len())
                .sum();
            let trigger_label = if plugin_action_count > 0 {
                format!("工具 ({plugin_action_count})")
            } else {
                "工具".to_owned()
            };
            let menu_open = self.actions_menu_window.is_some();
            bar = bar.child(
                div()
                    .id("web-actions-menu-trigger")
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(26.))
                    .px_2p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(if menu_open {
                        tokens.accent
                    } else {
                        tokens.text
                    }))
                    .bg(rgb(if menu_open {
                        tokens.accent_tint
                    } else {
                        tokens.surface_subtle
                    }))
                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                    .child(Icon::Puzzle.render(13.))
                    .child(SharedString::from(trigger_label))
                    .child(Icon::ChevronDown.render(12.))
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        this.toggle_actions_menu(event.position(), window, cx);
                    })),
            );

            if let Some(app) = active_app {
                for (idx, panel) in self
                    .right_sidebars
                    .iter()
                    .filter(|s| s.matches(&app.id, &current_url))
                    .enumerate()
                {
                    let panel_id = panel.id.clone();
                    let is_open =
                        self.active_right_sidebar_id.as_deref() == Some(panel.id.as_str());
                    bar = bar.child(
                        div()
                            .id(("web-right-sidebar-toggle", idx))
                            .flex()
                            .items_center()
                            .gap_1()
                            .h(px(26.))
                            .px_2p5()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .text_size(px(12.))
                            .text_color(rgb(if is_open {
                                tokens.accent
                            } else {
                                tokens.text
                            }))
                            .bg(rgb(if is_open {
                                tokens.accent_tint
                            } else {
                                tokens.surface_subtle
                            }))
                            .hover(|s| s.bg(rgb(tokens.surface_hover)))
                            .child(Icon::Clock.render(13.))
                            .child(SharedString::from(panel.title.clone()))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_right_sidebar(panel_id.clone(), cx);
                            })),
                    );
                }
            }
        }

        let external_url = if active_app.is_some_and(|app| app.id == harness::ID) {
            self.harness.login_url.clone().unwrap_or_default()
        } else {
            current_url.clone()
        };
        bar = bar
            .child(
                IconButton::new(Icon::External, "在系统浏览器中打开")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if external_url.starts_with("http://")
                            || external_url.starts_with("https://")
                        {
                            cx.open_url(&external_url);
                        }
                    })),
            )
            .child(
                IconButton::new(Icon::Trash, "重置当前会话")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.reset_active_session(cx);
                    })),
            );

        bar.into_any_element()
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let tokens = self.theme.tokens();
        let mut list = div().flex_1().min_h_0().flex().flex_col().gap_1().p_2();

        for app in &self.apps {
            let selected = self.active_app_id.as_deref() == Some(app.id.as_str());
            let app_id = app.id.clone();
            let close_id = app.id.clone();
            let remove_id = app.id.clone();
            let is_live = {
                #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
                {
                    self.sessions.iter().any(|s| s.app_id == app.id)
                }
                #[cfg(not(all(
                    feature = "webview",
                    any(target_os = "macos", target_os = "windows")
                )))]
                {
                    false
                }
            };
            let tweak_count = self.matching_tweaks(&app.id, &app.url).len();

            let mut row = div()
                .id(SharedString::from(format!("web-app-{}", app.id)))
                .debug_selector(|| format!("web-app-{}", app.id))
                .w_full()
                .px_2p5()
                .py_2()
                .rounded(px(7.))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .bg(if selected {
                    rgb(tokens.accent_tint)
                } else {
                    rgb(tokens.surface)
                })
                .hover(|s| {
                    s.bg(if selected {
                        rgb(tokens.accent_tint)
                    } else {
                        rgb(tokens.surface_subtle)
                    })
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_app(app_id.clone(), cx);
                }))
                .child(
                    app.icon
                        .to_icon()
                        .render(14.)
                        .text_color(if selected {
                            rgb(tokens.accent)
                        } else {
                            rgb(tokens.text_muted)
                        }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .truncate()
                                .text_size(px(12.5))
                                .font_weight(if selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(rgb(tokens.text))
                                .child(SharedString::from(app.name.clone())),
                        )
                        .when(tweak_count > 0, |col| {
                            col.child(
                                div()
                                    .text_size(px(10.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child(format!("{tweak_count} 个 UI 微调插件")),
                            )
                        }),
                );

            if is_live {
                row = row
                    .child(
                        div()
                            .size(px(6.))
                            .rounded_full()
                            .bg(rgb(tokens.success))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("web-app-close-{}", app.id)))
                            .p_0p5()
                            .rounded(px(4.))
                            .hover(|s| s.bg(rgb(tokens.border_subtle)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.close_session(&close_id, cx);
                            }))
                            .child(
                                Icon::Close
                                    .render(11.)
                                    .text_color(rgb(tokens.text_muted)),
                            ),
                    );
            } else {
                row = row.child(
                    div()
                        .id(SharedString::from(format!("web-app-del-{}", app.id)))
                        .p_0p5()
                        .rounded(px(4.))
                        .hover(|s| s.bg(rgb(tokens.border_subtle)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.open_remove_dialog(remove_id.clone(), cx);
                        }))
                        .child(
                            Icon::Trash
                                .render(11.)
                                .text_color(rgb(tokens.text_muted)),
                        ),
                );
            }

            list = list.child(row);
        }

        let header = div()
            .h(px(38.))
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(rgb(tokens.border_subtle))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child("AI 网页"),
            )
            .child(
                IconButton::new(Icon::Plus, "添加自定义网页")
                    .plain()
                    .theme(self.theme)
                    .render()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_add_dialog(cx);
                    })),
            );

        let footer = div()
            .px_2p5()
            .py_2()
            .border_t_1()
            .border_color(rgb(tokens.border_subtle))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(tokens.text_muted))
                    .child(format!("已加载 {} 个微调", self.tweaks.len())),
            )
            .when_some(self.open_plugins.clone(), |row, open_plugins| {
                row.child(
                    Button::new("插件")
                        .icon(Icon::Puzzle)
                        .kind(ButtonKind::Plain)
                        .size(ButtonSize::Small)
                        .theme(self.theme)
                        .render()
                        .on_click(move |_, window, cx| open_plugins(window, cx)),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(tokens.surface))
            .child(header)
            .child(list)
            .child(footer)
            .into_any_element()
    }

    fn render_add_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let form = self.add_dialog.as_ref()?;
        let tokens = self.theme.tokens();
        let weak_close = cx.entity().downgrade();
        let weak_toggle = cx.entity().downgrade();
        let isolated = form.isolated_profile;

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child("添加 Web 应用"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text_muted))
                            .child("名称"),
                    )
                    .child(form.name.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text_muted))
                            .child("网址"),
                    )
                    .child(form.url.clone()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(tokens.text_muted))
                            .child("代理（可选）"),
                    )
                    .child(form.proxy.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(rgb(tokens.text))
                                    .child("独立登录配置目录"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(tokens.text_muted))
                                    .child("开启后 Cookie 与默认站点隔离，适合多账号场景"),
                            ),
                    )
                    .child(
                        Switch::new("")
                            .checked(isolated)
                            .theme(self.theme)
                            .on_change(move |checked, _, cx| {
                                let _ = weak_toggle.update(cx, |this, cx| {
                                    if let Some(f) = this.add_dialog.as_mut() {
                                        f.isolated_profile = checked;
                                    }
                                    cx.notify();
                                });
                            })
                            .render(),
                    ),
            );

        if let Some(err) = &form.error {
            body = body.child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(tokens.danger))
                    .child(SharedString::from(err.clone())),
            );
        }

        body = body.child(
            div()
                .pt_2()
                .flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("取消")
                        .kind(ButtonKind::Plain)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_add_dialog(cx);
                        })),
                )
                .child(
                    Button::new("添加")
                        .kind(ButtonKind::Primary)
                        .theme(self.theme)
                        .render()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.submit_add_dialog(cx);
                        })),
                ),
        );

        Some(
            Dialog::new("web-add-app-dialog", body)
                .width(440.)
                .theme(self.theme)
                .on_close(move |_, _, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.close_add_dialog(cx);
                    });
                })
                .render()
                .into_any_element(),
        )
    }

    fn render_remove_dialog(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let app_id = self.pending_remove_app_id.as_deref()?;
        let app = self.apps.iter().find(|a| a.id == app_id)?;
        let tokens = self.theme.tokens();
        let weak_close = cx.entity().downgrade();

        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .text_size(px(12.5))
            .text_color(rgb(tokens.text_muted))
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(tokens.text))
                    .child("确认删除站点"),
            )
            .child(
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(rgb(tokens.border_subtle))
                    .bg(rgb(tokens.surface_subtle))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(tokens.text))
                            .child(SharedString::from(app.name.clone())),
                    )
                    .when(!app.url.is_empty(), |card| {
                        card.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(tokens.text_muted))
                                .truncate()
                                .child(SharedString::from(app.url.clone())),
                        )
                    }),
            )
            .child("将从 AI 网页侧边栏中移除该站点配置，后续可随时重新添加。")
            .child(
                div()
                    .pt_1()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("取消")
                            .kind(ButtonKind::Plain)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_remove_dialog(cx);
                            })),
                    )
                    .child(
                        Button::new("删除")
                            .kind(ButtonKind::Danger)
                            .theme(self.theme)
                            .render()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_remove_dialog(cx);
                            })),
                    ),
            );

        Some(
            Dialog::new("web-remove-app-dialog", body)
                .width(420.)
                .theme(self.theme)
                .on_close(move |_, _, cx| {
                    let _ = weak_close.update(cx, |this, cx| {
                        this.close_remove_dialog(cx);
                    });
                })
                .render()
                .into_any_element(),
        )
    }

    /// Reparent all live native WebView sessions to `raw_handle` (used when detaching
    /// into a popout window or rescuing child HWNDs back to the main window before the
    /// popout window is destroyed).
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub fn reparent_sessions_to_window(
        &mut self,
        raw_handle: gpui_glint::components::wry::raw_window_handle::RawWindowHandle,
        hide: bool,
        cx: &mut Context<Self>,
    ) {
        for session in &self.sessions {
            session.webview.update(cx, |v, cx| {
                if hide {
                    let _ = v.set_visible(false, cx);
                }
                let _ = v.reparent_to_raw_handle(raw_handle);
            });
        }
        cx.notify();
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

struct ActionsMenuPopup {
    theme: ThemePreset,
    focus_handle: gpui::FocusHandle,
    plugin_actions: Vec<(String, String, String, Icon)>,
    can_send_to_agent: bool,
    active_policy: TweakPolicy,
    parent: gpui::WeakEntity<WebWorkspace>,
    _activation_sub: gpui::Subscription,
}

impl ActionsMenuPopup {
    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.parent.update(cx, |ws, cx| {
            ws.actions_menu_window = None;
            cx.notify();
        });
        window.remove_window();
    }
}

impl Render for ActionsMenuPopup {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.theme.tokens();
        let mut panel = div()
            .id("web-actions-popup-root")
            .track_focus(&self.focus_handle)
            .size_full()
            .py_1p5()
            .bg(rgb(tokens.surface))
            .border_1()
            .border_color(rgb(tokens.border))
            .flex()
            .flex_col()
            .gap_0p5()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }));

        if !self.plugin_actions.is_empty() {
            panel = panel.child(
                div()
                    .h(px(22.))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(tokens.text_muted))
                    .child("插件动作"),
            );
            for (key, action_id, title, icon) in self.plugin_actions.clone() {
                let item_id = SharedString::from(format!("web-pop-act-{key}-{action_id}"));
                panel = panel.child(
                    div()
                        .id(item_id)
                        .h(px(30.))
                        .mx_1p5()
                        .px_2p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(rgb(tokens.text))
                        .hover(|s| s.bg(rgb(tokens.surface_hover)))
                        .child(icon.render(14.).text_color(rgb(tokens.text_muted)))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(SharedString::from(title)),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let _ = this.parent.update(cx, |ws, cx| {
                                ws.actions_menu_window = None;
                                ws.invoke_plugin_action(&key, &action_id, cx);
                                cx.notify();
                            });
                            window.remove_window();
                        })),
                );
            }
            panel = panel.child(
                div()
                    .my_1()
                    .mx_2()
                    .h(px(1.))
                    .bg(rgb(tokens.border_subtle)),
            );
        }

        if self.can_send_to_agent {
            panel = panel
                .child(
                    div()
                        .id("web-pop-send-to-agent")
                        .h(px(30.))
                        .mx_1p5()
                        .px_2p5()
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .cursor_pointer()
                        .text_size(px(12.5))
                        .text_color(rgb(tokens.text))
                        .hover(|s| s.bg(rgb(tokens.surface_hover)))
                        .child(Icon::Send.render(14.).text_color(rgb(tokens.text_muted)))
                        .child("选中发给 Agent")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let _ = this.parent.update(cx, |ws, cx| {
                                ws.actions_menu_window = None;
                                ws.extract_selection_to_agent(cx);
                                cx.notify();
                            });
                            window.remove_window();
                        })),
                )
                .child(
                    div()
                        .my_1()
                        .mx_2()
                        .h(px(1.))
                        .bg(rgb(tokens.border_subtle)),
                );
        }

        panel = panel.child(
            div()
                .h(px(22.))
                .px_3()
                .flex()
                .items_center()
                .text_size(px(11.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(tokens.text_muted))
                .child("微调策略"),
        );

        for policy in [TweakPolicy::StyleOnly, TweakPolicy::Full, TweakPolicy::Disabled] {
            let selected = self.active_policy == policy;
            let row_id = SharedString::from(format!("web-pop-policy-{}", policy.label()));
            panel = panel.child(
                div()
                    .id(row_id)
                    .h(px(30.))
                    .mx_1p5()
                    .px_2p5()
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .text_color(rgb(if selected {
                        tokens.accent
                    } else {
                        tokens.text
                    }))
                    .hover(|s| s.bg(rgb(tokens.surface_hover)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::Shield.render(14.).text_color(rgb(if selected {
                                tokens.accent
                            } else {
                                tokens.text_muted
                            })))
                            .child(policy.label()),
                    )
                    .when(selected, |row| {
                        row.child(Icon::Check.render(13.).text_color(rgb(tokens.accent)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let _ = this.parent.update(cx, |ws, cx| {
                            ws.actions_menu_window = None;
                            ws.set_active_tweak_policy(policy, cx);
                        });
                        window.remove_window();
                    })),
            );
        }

        panel
    }
}

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
fn parse_proxy_config(raw: &str) -> Option<gpui_glint::components::wry::ProxyConfig> {
    let trimmed = raw.trim();
    let (is_socks, rest) = if let Some(r) = trimmed.strip_prefix("socks5://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = trimmed.strip_prefix("https://") {
        (false, r)
    } else {
        (false, trimmed)
    };
    let host_port = rest.split('/').next()?.trim();
    let (host, port) = host_port.rsplit_once(':')?;
    if host.is_empty() || port.parse::<u16>().is_err() {
        return None;
    }
    let endpoint = gpui_glint::components::wry::ProxyEndpoint {
        host: host.to_owned(),
        port: port.to_owned(),
    };
    Some(if is_socks {
        gpui_glint::components::wry::ProxyConfig::Socks5(endpoint)
    } else {
        gpui_glint::components::wry::ProxyConfig::Http(endpoint)
    })
}

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
struct OwnedWindowHandle(gpui_glint::components::wry::raw_window_handle::RawWindowHandle);

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
impl gpui_glint::components::wry::raw_window_handle::HasWindowHandle for OwnedWindowHandle {
    fn window_handle(
        &self,
    ) -> Result<
        gpui_glint::components::wry::raw_window_handle::WindowHandle<'_>,
        gpui_glint::components::wry::raw_window_handle::HandleError,
    > {
        // SAFETY: `OwnedWindowHandle` is only used on the main UI thread inside a
        // `window.spawn` task tied to the lifetime of the owning GPUI window.
        Ok(unsafe {
            gpui_glint::components::wry::raw_window_handle::WindowHandle::borrow_raw(self.0)
        })
    }
}

#[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
fn fnv1a_32(input: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in input.as_bytes() {
        hash ^= u32::from(*byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}
