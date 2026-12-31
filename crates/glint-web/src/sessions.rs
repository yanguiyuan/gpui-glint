use super::*;

impl WebWorkspace {
    pub(super) fn sync_native_visibility(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn reapply_tweaks_to_live_sessions(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn schedule_active_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let is_dark = self.theme(cx).is_dark();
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
                    // the shell pushes the updated pane visibility back to us.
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

    pub(super) fn select_app(&mut self, app_id: String, cx: &mut Context<Self>) {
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

    pub(super) fn set_active_tweak_policy(&mut self, next: TweakPolicy, cx: &mut Context<Self>) {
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

    pub(super) fn close_session(&mut self, app_id: &str, cx: &mut Context<Self>) {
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

    pub(super) fn reset_active_session(&mut self, cx: &mut Context<Self>) {
        if let Some(active_id) = self.active_app_id.clone() {
            self.close_session(&active_id, cx);
        }
    }

    pub(super) fn copy_url(&mut self, url: String, cx: &mut Context<Self>) {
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

    /// Reparent all live native WebView sessions to `raw_handle` (used when detaching
    /// into a popout window or rescuing child HWNDs back to the main window before the
    /// popout window is destroyed).
    #[cfg(all(feature = "webview", any(target_os = "macos", target_os = "windows")))]
    pub fn reparent_sessions_to_window(
        &mut self,
        raw_handle: gpui_glint::components::wry::raw_window_handle::RawWindowHandle,
        cx: &mut Context<Self>,
    ) {
        // A deferred creation captured the previous window's native handle.
        // The next visible render will reschedule it on the new window.
        self._create_task = None;
        self.creating_app_id = None;
        for session in &self.sessions {
            session.webview.update(cx, |v, cx| {
                // Keep children hidden until the new owner lays them out.
                let _ = v.set_visible(false, cx);
                let _ = v.reparent_to_raw_handle(raw_handle);
            });
        }
        cx.notify();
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
