mod host;
mod tests;
mod views;

use super::*;
use gpui::{EventEmitter, SharedString};
use std::sync::{Arc, atomic::Ordering};

pub(crate) type OAuthBrowserOpener =
    std::rc::Rc<dyn Fn(usize, &str, &mut App) -> Result<(), String>>;

#[derive(Clone)]
pub(crate) struct OAuthHostContext {
    pub(super) selected_auth: Option<String>,
    pub(super) bearer_input: Entity<TextEntry>,
    pub(super) sending: bool,
    pub(super) presets: Vec<plugins::PresetEntry>,
    pub(super) environment_values: environment::EnvironmentValues,
    pub(super) environment_name: String,
    pub(super) oauth_namespace: String,
}

pub(crate) enum OAuthEvent {
    ChangeAuthMode { mode: usize, inherit: bool },
    SelectInheritedProfile(SharedString),
    SecretChanged(String),
    Authorize,
    ExchangeManual,
    RefreshToken,
    ForgetToken,
    ApplyPreset(String),
}

pub(crate) struct OAuthView {
    pub(super) inheritance: Entity<Select>,
    pub(super) inherited_fields: [Entity<TextEntry>; 2],
    pub(super) inherited_mode: usize,
    pub(super) config: oauth::Config,
    pub(super) fields: [Entity<TextEntry>; 5],
    pub(crate) secret: Entity<TextEntry>,
    pub(super) callback: Entity<TextEntry>,
    pub(super) ready: Option<(String, oauth::Access)>,
    pub(super) message: String,
    pub(crate) error: Option<String>,
    pub(crate) pending: Option<Arc<oauth::Session>>,
    pub(super) pending_key: Option<String>,
    pub(super) task: Option<Task<()>>,
    generation: u64,
    show_advanced: bool,
    pub(super) show_presets: bool,
    form_scroll: gpui::ScrollHandle,
    host_context: Option<OAuthHostContext>,
    suppress_secret_emit: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OAuthEvent> for OAuthView {}

impl Drop for OAuthView {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl OAuthView {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let inheritance = cx.new(|cx| Select::new([], cx).placeholder("选择目录授权方案"));
        let inherited_fields = std::array::from_fn(|_| {
            cx.new(|cx| TextEntry::new(cx, "", "").font_size(12.).read_only(true))
        });
        let fields = std::array::from_fn(|index| {
            let placeholder = [
                "https://…/authorize",
                "https://…/token",
                "Client ID 或 {{client_id}}",
                "与服务商后台登记的地址一致",
                "填写需要授权的权限",
            ][index];
            cx.new(|cx| TextEntry::new(cx, placeholder, "").font_size(12.))
        });
        let secret =
            cx.new(|cx| TextEntry::new(cx, "Client Secret 或 {{client_secret}}", "").font_size(12.));
        let callback = cx.new(|cx| {
            TextEntry::new(cx, "粘贴含 code 与 state 的完整回调地址", "").font_size(12.)
        });

        let mut subscriptions = Vec::new();
        for field in &fields {
            subscriptions.push(cx.observe(field, |this: &mut Self, _, cx| {
                this.cancel();
                this.ready = None;
                this.error = None;
                cx.notify();
            }));
        }
        subscriptions.push(cx.observe(&secret, |this: &mut Self, entry, cx| {
            if this.suppress_secret_emit {
                return;
            }
            let value = entry.read(cx).value().to_owned();
            cx.emit(OAuthEvent::SecretChanged(value));
            cx.notify();
        }));
        subscriptions.push(cx.subscribe(
            &inheritance,
            |_, _, event: &SelectEvent, cx| {
                let SelectEvent::Changed(value) = event;
                cx.emit(OAuthEvent::SelectInheritedProfile(value.clone()));
            },
        ));

        Self {
            inheritance,
            inherited_fields,
            inherited_mode: 2,
            config: oauth::Config::default(),
            fields,
            secret,
            callback,
            ready: None,
            message: "尚未授权".into(),
            error: None,
            pending: None,
            pending_key: None,
            task: None,
            generation: 0,
            show_advanced: false,
            show_presets: false,
            form_scroll: gpui::ScrollHandle::new(),
            host_context: None,
            suppress_secret_emit: false,
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn sync_host_context(&mut self, ctx: OAuthHostContext) {
        self.host_context = Some(ctx);
    }

    pub(crate) fn snapshot(&self, cx: &App) -> oauth::Config {
        let mut config = self.config.clone();
        config.authorization_url = self.fields[0].read(cx).value().trim().into();
        config.token_url = self.fields[1].read(cx).value().trim().into();
        config.client_id = self.fields[2].read(cx).value().trim().into();
        config.redirect_uri = self.fields[3].read(cx).value().trim().into();
        config.scope = self.fields[4].read(cx).value().trim().into();
        config.client_secret = self.secret.read(cx).value().into();
        config
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.task.is_some() || self.pending.is_some()
    }

    pub(super) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        if let Some(session) = self.pending.take() {
            session.cancelled.store(true, Ordering::Release);
        }
        self.task = None;
        self.pending_key = None;
    }

    pub(crate) fn reset_session(&mut self) {
        self.cancel();
        self.ready = None;
    }

    pub(crate) fn on_environment_changed(&mut self, cx: &mut Context<Self>) {
        self.cancel();
        self.ready = None;
        self.message = "环境已切换，发送时检查该环境的授权".into();
        cx.notify();
    }

    pub(crate) fn set_inherited_mode(&mut self, mode: usize) {
        self.inherited_mode = mode;
    }

    pub(super) fn inherited_mode(&self) -> usize {
        self.inherited_mode
    }

    pub(crate) fn set_reference_inputs(
        &self,
        resolver: TextReferenceResolver,
        completions: Vec<TextCompletion>,
        cx: &mut Context<Self>,
    ) {
        for entry in self
            .fields
            .iter()
            .chain(std::iter::once(&self.secret))
            .chain(self.inherited_fields.iter())
        {
            entry.update(cx, |entry, cx| {
                entry.set_reference_resolver(Some(resolver.clone()), cx);
                entry.set_completions(completions.clone(), cx);
            });
        }
    }

    pub(super) fn set_inheritance_options(
        &self,
        options: Vec<SelectOption>,
        selected: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.inheritance.update(cx, |field, cx| {
            field.set_options(options, cx);
            field.set_selected(selected, cx);
        });
    }

    pub(super) fn set_ready(
        &mut self,
        ready: Option<(String, oauth::Access)>,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.ready = ready;
        self.error = None;
        self.message = message.into();
        cx.notify();
    }

    pub(super) fn set_error(&mut self, error: Option<String>, cx: &mut Context<Self>) {
        self.error = error;
        cx.notify();
    }

    pub(crate) fn load(&mut self, config: oauth::Config, cx: &mut Context<Self>) {
        self.cancel();
        self.suppress_secret_emit = true;
        for (field, value) in self
            .inherited_fields
            .iter()
            .zip([&config.client_id, &config.scope])
        {
            field.update(cx, |entry, cx| entry.set_value(value.clone(), cx));
        }
        for (field, value) in self.fields.iter().zip([
            &config.authorization_url,
            &config.token_url,
            &config.client_id,
            &config.redirect_uri,
            &config.scope,
        ]) {
            field.update(cx, |entry, cx| entry.set_value(value.clone(), cx));
        }
        let secret = config.client_secret.clone();
        self.config = config;
        self.show_advanced = false;
        self.show_presets = false;
        self.form_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.ready = None;
        self.secret
            .update(cx, |entry, cx| entry.set_value(secret, cx));
        self.callback
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.suppress_secret_emit = false;
        self.message = "发送时自动读取系统凭据；未授权时请先授权".into();
        self.error = None;
    }

    pub(super) fn begin_authorization(
        &mut self,
        session: Arc<oauth::Session>,
        key: String,
        cx: &mut Context<Self>,
    ) {
        self.cancel();
        self.error = None;
        self.ready = None;
        self.pending = Some(session);
        self.pending_key = Some(key);
        self.message = "等待浏览器授权，10 分钟后超时".into();
        cx.notify();
    }

    pub(super) fn fail_browser_open(&mut self, error: String, cx: &mut Context<Self>) {
        self.cancel();
        self.error = Some(error);
        self.message = "无法打开授权浏览器".into();
        cx.notify();
    }

    pub(super) fn start_loopback_exchange(
        &mut self,
        session: Arc<oauth::Session>,
        key: String,
        secret: String,
        proxy: environment::ProxySettings,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let code = session.wait()?;
                    session
                        .exchange(&key, &code, &secret, &proxy)
                        .map(|access| (key, access))
                })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_session(generation, result, cx));
        }));
    }

    pub(super) fn start_manual_exchange(
        &mut self,
        resolved_config: Result<oauth::Config, String>,
        expected_key: String,
        secret: Result<String, String>,
        proxy: environment::ProxySettings,
        cx: &mut Context<Self>,
    ) {
        if self.task.is_some() {
            return;
        }
        let Some(session) = self.pending.clone() else {
            self.error = Some("请先点击授权，再粘贴本次回调地址".into());
            cx.notify();
            return;
        };
        if resolved_config.as_ref() != Ok(&session.config)
            || self.pending_key.as_deref() != Some(expected_key.as_str())
        {
            self.cancel();
            self.error = Some("授权配置或环境已变更，请重新授权".into());
            cx.notify();
            return;
        }
        let secret = match secret {
            Ok(secret) => secret,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        let code = match session.code(self.callback.read(cx).value()) {
            Ok(code) => code,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        self.callback
            .update(cx, |entry, cx| entry.set_value("", cx));
        self.message = "正在换取 Token…".into();
        let generation = self.generation;
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    session
                        .exchange(&expected_key, &code, &secret, &proxy)
                        .map(|access| (expected_key, access))
                })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_session(generation, result, cx));
        }));
        cx.notify();
    }

    pub(super) fn start_manage(
        &mut self,
        forget: bool,
        config: oauth::Config,
        key: String,
        proxy: environment::ProxySettings,
        cx: &mut Context<Self>,
    ) {
        let generation = self.generation;
        self.message = if forget {
            "正在清除本地授权…"
        } else {
            "正在刷新授权…"
        }
        .into();
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if forget {
                        oauth::forget(&key).map(|_| None)
                    } else {
                        oauth::access(&config, &key, true, &proxy).map(|access| Some((key, access)))
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok(None) => {
                        this.task = None;
                        this.error = None;
                        this.message =
                            "已清除本地凭据；服务商端授权可到其账号设置中撤销".into();
                    }
                    Ok(Some(ready)) => this.finish_session(generation, Ok(ready), cx),
                    Err(error) => this.finish_session(generation, Err(error), cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn finish_session(
        &mut self,
        generation: u64,
        result: Result<(String, oauth::Access), String>,
        cx: &mut Context<Self>,
    ) {
        if self.generation != generation {
            return;
        }
        self.pending = None;
        self.pending_key = None;
        self.task = None;
        match result {
            Ok(ready) => {
                self.message = format!(
                    "已授权 · 到期时间 {}",
                    chrono::DateTime::from_timestamp(ready.1.expires_at as i64, 0)
                        .map(|date| date
                            .with_timezone(&chrono::Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string())
                        .unwrap_or_default()
                );
                self.ready = Some(ready);
                self.error = None;
            }
            Err(error) => {
                self.ready = None;
                self.error = Some(error);
                self.message = "授权未完成".into();
            }
        }
        cx.notify();
    }
}
