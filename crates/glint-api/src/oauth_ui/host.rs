use super::{OAuthEvent, OAuthHostContext};
use crate::*;
use std::sync::Arc;

impl Workbench {
    pub(crate) fn oauth_host_context(&self, cx: &App) -> OAuthHostContext {
        let auth = self.authentication.read(cx);
        let selected_auth = auth.value().selected.as_ref().map(|s| s.to_string());
        let bearer_input = auth.text_input();
        let presets = plugins::oauth_presets(&self.enabled_plugin_catalog(cx));
        let environment_values = self.active_environment_values(cx);
        let environment_name = self
            .environment_name(self.selected_environment(cx))
            .to_owned();
        OAuthHostContext {
            selected_auth,
            bearer_input,
            sending: self.sending.is_some(),
            presets,
            environment_values,
            environment_name,
            oauth_namespace: self.oauth_namespace.clone(),
        }
    }

    pub(crate) fn handle_oauth_event(&mut self, event: &OAuthEvent, cx: &mut Context<Self>) {
        match event {
            OAuthEvent::ChangeAuthMode { mode, inherit } => {
                self.change_auth_mode(*mode, *inherit, cx);
            }
            OAuthEvent::SelectInheritedProfile(value) => {
                let value = value.clone();
                self.authentication
                    .update(cx, |f, cx| f.set_selected(Some(value), cx));
                self.sync_inherited_auth(cx);
                self.refresh_auth_profiles(cx);
                self.schedule_persist(cx);
                cx.notify();
            }
            OAuthEvent::SecretChanged(secret) => {
                self.oauth_secret_changed(secret, cx);
            }
            OAuthEvent::Authorize => self.oauth_authorize(cx),
            OAuthEvent::ExchangeManual => self.oauth_exchange_manual(cx),
            OAuthEvent::RefreshToken => self.oauth_manage(false, cx),
            OAuthEvent::ForgetToken => self.oauth_manage(true, cx),
            OAuthEvent::ApplyPreset(key) => self.oauth_apply_preset(key, cx),
        }
    }

    pub(super) fn oauth_secret_changed(&mut self, secret: &str, cx: &mut Context<Self>) {
        if let Some(id) = self.snapshot(cx).auth_profile
            && let Some((collection, group)) = self
                .workspace
                .request(self.active)
                .map(|r| (r.collection.clone(), r.group.clone()))
            && let Some(groups) = self
                .workspace
                .collections
                .iter_mut()
                .find(|g| g.collection == collection)
        {
            let path = groups
                .auth_profiles(&group)
                .into_iter()
                .find(|(_, p)| p.id == id)
                .map(|(path, _)| path.to_owned());
            if let Some(path) = path
                && let Some(config) = groups
                    .defaults
                    .get_mut(&path)
                    .and_then(|d| d.auth_profiles.iter_mut().find(|p| p.id == id))
                    .and_then(|p| p.oauth.as_mut())
                && config.client_secret != secret
            {
                config.client_secret = secret.to_owned();
                self.workspace.storage_dirty = true;
            }
        }
        self.schedule_persist(cx);
    }

    pub(crate) fn refresh_auth_profiles(&mut self, cx: &mut Context<Self>) {
        let selected = self.authentication.read(cx).value().selected.clone();
        let options = self.request_auth_options();
        self.authentication
            .update(cx, |field, cx| field.set_options(options, cx));
        let mode = self.oauth.read(cx).inherited_mode();
        let mut options = Vec::new();
        if let Some(request) = self.workspace.request(self.active)
            && let Some(groups) = self
                .workspace
                .collections
                .iter()
                .find(|g| g.collection == request.collection)
        {
            options.extend(
                groups
                    .auth_profiles(&request.group)
                    .into_iter()
                    .filter(|(_, p)| {
                        if mode == 2 {
                            p.oauth.is_some()
                        } else if mode == 1 {
                            p.oauth.is_none()
                        } else {
                            false
                        }
                    })
                    .map(|(path, p)| {
                        SelectOption::new(
                            format!("profile:{}", p.id),
                            format!(
                                "{} / {}",
                                if path.is_empty() {
                                    &groups.collection
                                } else {
                                    path
                                },
                                p.name
                            ),
                        )
                    }),
            );
        }
        let selected_profile = selected.filter(|v| v.starts_with("profile:"));
        self.oauth.update(cx, |view, cx| {
            view.set_inheritance_options(options, selected_profile, cx);
        });
    }

    pub(super) fn change_auth_mode(
        &mut self,
        mode: usize,
        inherit: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = if inherit && mode == 0 {
            self.workspace
                .request(self.active)
                .and_then(|r| {
                    let groups = self
                        .workspace
                        .collections
                        .iter()
                        .find(|g| g.collection == r.collection)?;
                    let profiles = groups.auth_profiles(&r.group);
                    let default = groups.request_defaults(&r.group).auth_profile;
                    let profile = profiles
                        .iter()
                        .find(|(_, p)| Some(&p.id) == default.as_ref())
                        .or_else(|| profiles.first())?
                        .1;
                    Some(if profile.oauth.is_some() { 2 } else { 1 })
                })
                .unwrap_or(2)
        } else {
            mode
        };
        self.oauth.update(cx, |view, cx| {
            view.reset_session();
            view.set_error(None, cx);
            view.set_inherited_mode(mode);
        });
        let mut selected = ["none", "bearer", "oauth2"][mode].to_owned();
        if inherit {
            selected = "profile:".into();
            if let Some(r) = self.workspace.request(self.active)
                && let Some(g) = self
                    .workspace
                    .collections
                    .iter()
                    .find(|g| g.collection == r.collection)
                && let Some((_, p)) = g.auth_profiles(&r.group).into_iter().find(|(_, p)| {
                    mode == 2 && p.oauth.is_some() || mode == 1 && p.oauth.is_none()
                })
            {
                selected = format!("profile:{}", p.id);
            }
        }
        self.authentication.update(cx, |f, cx| {
            f.set_selected(Some(selected.into()), cx);
            f.set_input_disabled(inherit || mode != 1, cx);
        });
        self.sync_inherited_auth(cx);
        self.refresh_auth_profiles(cx);
        self.schedule_persist(cx);
        cx.notify();
    }

    pub(crate) fn auth_is_oauth(&self, cx: &App) -> bool {
        let selected = self.authentication.read(cx).value().selected.as_deref();
        selected == Some("oauth2")
            || selected.is_some_and(|s| s.starts_with("profile:"))
                && self.oauth.read(cx).inherited_mode() == 2
    }

    pub(crate) fn request_auth_options(&self) -> Vec<SelectOption> {
        let mut options = vec![
            SelectOption::new("none", "No Auth"),
            SelectOption::new("bearer", "Bearer（独立配置）"),
            SelectOption::new("oauth2", "OAuth 2.0（独立配置）"),
        ];
        if let Some(request) = self.workspace.request(self.active)
            && let Some(groups) = self
                .workspace
                .collections
                .iter()
                .find(|g| g.collection == request.collection)
        {
            options.extend(groups.auth_profiles(&request.group).into_iter().map(
                |(path, profile)| {
                    SelectOption::new(
                        format!("profile:{}", profile.id),
                        format!(
                            "继承 · {} / {}",
                            if path.is_empty() {
                                &groups.collection
                            } else {
                                path
                            },
                            profile.name
                        ),
                    )
                },
            ));
        }
        options
    }

    pub(crate) fn resolve_request_auth(&self, draft: &mut Draft) -> Result<(), String> {
        if draft.auth_profile.is_none() {
            return Ok(());
        }
        let request = self.workspace.request(self.active).ok_or("请求不存在")?;
        self.workspace
            .collections
            .iter()
            .find(|g| g.collection == request.collection)
            .ok_or("授权所属集合不存在")?
            .resolve_auth(&request.group, draft)
    }

    pub(crate) fn sync_inherited_auth(&mut self, cx: &mut Context<Self>) {
        let mut draft = self.snapshot(cx);
        if draft.auth_profile.is_some() {
            match self.resolve_request_auth(&mut draft) {
                Ok(()) => {
                    let mode = if draft.oauth.is_some() { 2 } else { 1 };
                    let config = draft.oauth.unwrap_or_default();
                    let changed = self.oauth.read(cx).snapshot(cx) != config;
                    self.oauth.update(cx, |view, cx| {
                        view.set_inherited_mode(mode);
                        if changed {
                            view.load(config, cx);
                        }
                    });
                }
                Err(error) => {
                    self.oauth.update(cx, |view, cx| {
                        view.load(oauth::Config::default(), cx);
                        view.set_error(Some(error), cx);
                    });
                }
            }
        }
    }

    pub(super) fn oauth_resolve(
        &self,
        config: &oauth::Config,
        cx: &App,
    ) -> Result<oauth::Config, String> {
        let values = self.active_environment_values(cx);
        config.resolve(&template::TemplateResolver::new(&values))
    }

    pub(super) fn oauth_secret(&self, cx: &App) -> Result<String, String> {
        let values = self.active_environment_values(cx);
        let raw = self.oauth.read(cx).secret.read(cx).value().to_owned();
        template::TemplateResolver::new(&values)
            .resolve(&raw)
            .map_err(|_| "Client Secret 模板解析失败，请检查当前环境变量".into())
    }

    pub(super) fn oauth_key(&self, config: &oauth::Config, cx: &App) -> String {
        // Different workspace paths and environments must never share a credential implicitly.
        config.key(&format!(
            "{}\n{}",
            self.oauth_namespace,
            self.environment_name(self.selected_environment(cx))
        ))
    }

    pub(crate) fn oauth_before_send(&mut self, cx: &mut Context<Self>) -> bool {
        let draft = self.snapshot(cx);
        let mut resolved = draft.clone();
        if let Err(error) = self.resolve_request_auth(&mut resolved) {
            self.error = Some(error.clone());
            self.oauth
                .update(cx, |view, cx| view.set_error(Some(error), cx));
            cx.notify();
            return true;
        }
        let Some(config) = resolved.oauth.clone() else {
            return false;
        };
        let config = match self.oauth_resolve(&config, cx) {
            Ok(config) => config,
            Err(error) => {
                self.oauth
                    .update(cx, |view, cx| view.set_error(Some(error.clone()), cx));
                self.error = Some(error);
                cx.notify();
                return true;
            }
        };
        let key = self.oauth_key(&config, cx);
        let ready_valid = self
            .oauth
            .read(cx)
            .ready
            .as_ref()
            .is_some_and(|(stored, access)| stored == &key && access.valid());
        if ready_valid {
            return false;
        }
        if self.oauth.read(cx).is_busy() {
            self.error = Some("请先完成或取消正在进行的 OAuth 授权".into());
            cx.notify();
            return true;
        }
        let request_id = self.workspace.entries[self.active].request.id.clone();
        let environment = self.selected_environment(cx);
        let proxy = self.effective_proxy(environment);
        self.notice = "检查 OAuth 授权及有效期…".into();
        self.sending = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    oauth::access(&config, &key, false, &proxy).map(|access| (key, access))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.sending = None;
                if this.workspace.request(this.active).map(|r| &r.id) != Some(&request_id)
                    || this.selected_environment(cx) != environment
                    || this.snapshot(cx) != draft
                {
                    return;
                }
                match result {
                    Ok(ready) => {
                        this.oauth
                            .update(cx, |view, cx| view.set_ready(Some(ready), "授权有效", cx));
                        this.send(cx);
                    }
                    Err(error) => {
                        this.oauth
                            .update(cx, |view, cx| view.set_error(Some(error.clone()), cx));
                        this.error = Some(error.clone());
                        this.notice = error.clone();
                        this.request_error_toast(
                            "OAuth 授权不可用",
                            this.environment_name(environment).to_owned().as_str(),
                            &error,
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(crate) fn oauth_attach(
        &self,
        request: PreparedRequest,
        draft: &Draft,
        cx: &App,
    ) -> Result<PreparedRequest, String> {
        if let Some(config) = &draft.oauth {
            let config = self.oauth_resolve(config, cx)?;
            let key = self.oauth_key(&config, cx);
            let oauth_view = self.oauth.read(cx);
            let access = oauth_view
                .ready
                .as_ref()
                .filter(|(saved, access)| saved == &key && access.valid())
                .ok_or("OAuth 授权不可用，请重新发送以刷新")?;
            request.with_oauth_token(&access.1.token)
        } else {
            Ok(request)
        }
    }

    pub(crate) fn oauth_authorize(&mut self, cx: &mut Context<Self>) {
        if self.sending.is_some() || self.oauth.read(cx).is_busy() {
            return;
        }
        let mut draft = self.snapshot(cx);
        if let Err(error) = self.resolve_request_auth(&mut draft) {
            self.oauth
                .update(cx, |view, cx| view.set_error(Some(error), cx));
            return;
        }
        let raw_config = self.oauth.read(cx).snapshot(cx);
        let config = match self.oauth_resolve(&raw_config, cx) {
            Ok(config) => config,
            Err(error) => {
                self.oauth
                    .update(cx, |view, cx| view.set_error(Some(error), cx));
                return;
            }
        };
        let secret = match self.oauth_secret(cx) {
            Ok(secret) => secret,
            Err(error) => {
                self.oauth
                    .update(cx, |view, cx| view.set_error(Some(error), cx));
                return;
            }
        };
        let session = match oauth::Session::start(config.clone()) {
            Ok(session) => Arc::new(session),
            Err(error) => {
                self.oauth
                    .update(cx, |view, cx| view.set_error(Some(error), cx));
                return;
            }
        };
        let key = self.oauth_key(&config, cx);
        self.oauth
            .update(cx, |view, cx| view.begin_authorization(session.clone(), key.clone(), cx));
        self.capture_draft(cx);
        self.persist(cx);
        if let Err(error) = self.open_oauth_browser(&session.url, cx) {
            self.oauth
                .update(cx, |view, cx| view.fail_browser_open(error, cx));
            return;
        }
        if !config.manual_callback {
            let proxy = self.effective_proxy(self.selected_environment(cx));
            self.oauth.update(cx, |view, cx| {
                view.start_loopback_exchange(session, key, secret, proxy, cx);
            });
        }
        cx.notify();
    }

    pub(crate) fn prepare_oauth_proxy(
        &mut self,
        environment: usize,
        directory: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Result<u16, String> {
        let settings = self.effective_proxy(environment);
        settings.validate()?;
        if !settings.enabled {
            return Err("当前环境未启用代理".into());
        }
        let id = self.workspace.environments[environment]
            .variables
            .proxy_id
            .clone()
            .unwrap_or_else(|| format!("oauth-environment-{environment}"));
        self.proxy
            .update(cx, |view, cx| view.prepare_oauth_proxy_with(id, settings, directory, cx))
    }

    pub(crate) fn open_oauth_browser(
        &mut self,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let environment = self.selected_environment(cx);
        if !self.effective_proxy(environment).enabled {
            cx.open_url(url);
            return Ok(());
        }
        if let Some(open) = self.oauth_browser_opener.clone() {
            return open(environment, url, cx);
        }
        self.open_oauth_proxy_browser(environment, url, cx)
    }

    pub(crate) fn open_oauth_proxy_browser(
        &mut self,
        environment: usize,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let browser = self
            .proxy
            .read(cx)
            .chrome_browser()
            .ok_or("当前环境已启用代理，但未找到 Google Chrome，请安装后重试")?;
        let directory = proxy_ui::ProxyView::browser_directory()?;
        let port = self.prepare_oauth_proxy(environment, &directory, cx)?;
        proxy_service::browser::launch_oauth(&browser, &directory, port, url)
    }

    pub(super) fn oauth_exchange_manual(&mut self, cx: &mut Context<Self>) {
        if self.sending.is_some() {
            return;
        }
        let raw_config = self.oauth.read(cx).snapshot(cx);
        let resolved = self.oauth_resolve(&raw_config, cx);
        let expected_key = self
            .oauth
            .read(cx)
            .pending
            .as_ref()
            .map(|session| self.oauth_key(&session.config, cx))
            .unwrap_or_default();
        let secret = self.oauth_secret(cx);
        let proxy = self.effective_proxy(self.selected_environment(cx));
        self.oauth.update(cx, |view, cx| {
            view.start_manual_exchange(resolved, expected_key, secret, proxy, cx);
        });
    }

    pub(super) fn oauth_manage(&mut self, forget: bool, cx: &mut Context<Self>) {
        if self.sending.is_some() || self.oauth.read(cx).task.is_some() {
            return;
        }
        let raw_config = self.oauth.read(cx).snapshot(cx);
        self.oauth.update(cx, |view, _| view.reset_session());
        let config = match self.oauth_resolve(&raw_config, cx) {
            Ok(config) => config,
            Err(error) => {
                self.oauth
                    .update(cx, |view, cx| view.set_error(Some(error), cx));
                return;
            }
        };
        let key = self.oauth_key(&config, cx);
        let proxy = self.effective_proxy(self.selected_environment(cx));
        self.oauth.update(cx, |view, cx| {
            view.start_manage(forget, config, key, proxy, cx);
        });
    }

    fn oauth_apply_preset(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.sending.is_some() || self.oauth.read(cx).is_busy() {
            return;
        }
        let preset = plugins::oauth_presets(&self.enabled_plugin_catalog(cx))
            .into_iter()
            .find(|entry| entry.key == key);
        let result = preset
            .ok_or("预设插件已移除或更新，请重新选择".to_owned())
            .and_then(|entry| entry.preset.config());
        match result {
            Ok(config) => self.oauth.update(cx, |view, cx| view.load(config, cx)),
            Err(error) => self.oauth.update(cx, |view, cx| {
                view.set_error(Some(error), cx);
                view.show_presets = false;
            }),
        }
        cx.notify();
    }
}
